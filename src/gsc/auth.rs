use crate::error::{Error, Result};
use crate::gsc::client::{parse_json, read_text, Http};
use crate::gsc::{system_clock, Clock};
use crate::js;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use reqwest::header::CONTENT_TYPE;
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use serde_json::{json, Map, Value};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::{timeout_at, Instant};

pub const SCOPES: &str = "https://www.googleapis.com/auth/webmasters";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

const TOKEN_TIMEOUT: Duration = Duration::from_millis(30000);
const PKCS8_HEADER: &str = "-----BEGIN PRIVATE KEY-----";
const PKCS8_FOOTER: &str = "-----END PRIVATE KEY-----";

#[derive(Clone, Debug, Default)]
pub struct KeySource {
    pub inline: Option<String>,
    pub path: Option<String>,
}

struct Key {
    client_email: Value,
    private_key: Value,
    private_key_id: Option<Value>,
}

#[derive(Default)]
struct State {
    cached: Option<(String, f64)>,
    key: Option<Key>,
}

pub struct TokenProvider {
    source: KeySource,
    token_url: String,
    clock: Clock,
    http: Http,
    state: Mutex<State>,
}

impl TokenProvider {
    pub fn new(source: KeySource) -> Self {
        Self::with(source, TOKEN_URL, system_clock())
    }

    pub fn with(source: KeySource, token_url: &str, clock: Clock) -> Self {
        Self {
            source,
            token_url: token_url.to_string(),
            clock,
            http: Http::default(),
            state: Mutex::new(State::default()),
        }
    }

    pub async fn token(&self) -> Result<String> {
        let mut state = self.state.lock().await;
        let now = ((self.clock)() / 1000.0).floor();
        if let Some((token, expires_at)) = &state.cached {
            if *expires_at > now + 60.0 {
                return Ok(token.clone());
            }
        }
        let key = match state.key.take() {
            Some(key) => key,
            None => load_key(&self.source).await?,
        };
        let signed = assertion(&key, now);
        state.key = Some(key);
        let assertion = signed?;

        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer")
            .append_pair("assertion", &assertion)
            .finish();
        let deadline = Instant::now() + TOKEN_TIMEOUT;
        let request = self
            .http
            .client()?
            .post(&self.token_url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send();
        let res = match timeout_at(deadline, request).await {
            Err(_) => {
                return Err(Error::named(
                    "TimeoutError",
                    "The operation was aborted due to timeout",
                ))
            }
            Ok(Err(_)) => return Err(Error::named("TypeError", "fetch failed")),
            Ok(Ok(res)) => res,
        };
        let status = res.status();
        let text = read_text(res, deadline).await?;
        if !status.is_success() {
            return Err(Error::new(format!(
                "Google token exchange failed: {} {}: {}",
                status.as_u16(),
                status.canonical_reason().unwrap_or(""),
                text
            )));
        }
        let json = parse_json(&text)?;
        if json.is_null() {
            return Err(Error::null_read("access_token"));
        }
        let access_token = js::prop(&json, "access_token");
        if !js::truthy(access_token) {
            return Err(Error::new("Google token exchange returned no access_token"));
        }
        let token = match access_token {
            Some(Value::String(s)) => s.clone(),
            Some(other) => js::stringify(other),
            None => String::new(),
        };
        let expires_in = js::prop(&json, "expires_in")
            .and_then(Value::as_f64)
            .unwrap_or(3600.0);
        state.cached = Some((token.clone(), now + expires_in));
        Ok(token)
    }
}

async fn read_key_file(path: &str) -> Result<String> {
    match tokio::fs::read(path).await {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) => Err(Error::new(match e.kind() {
            std::io::ErrorKind::NotFound => {
                format!("ENOENT: no such file or directory, open '{path}'")
            }
            std::io::ErrorKind::PermissionDenied => {
                format!("EACCES: permission denied, open '{path}'")
            }
            std::io::ErrorKind::IsADirectory => {
                "EISDIR: illegal operation on a directory, read".to_string()
            }
            _ => e.to_string(),
        })),
    }
}

async fn load_key(source: &KeySource) -> Result<Key> {
    let raw = match (&source.inline, &source.path) {
        (Some(inline), _) if !js::trim(inline).is_empty() => inline.clone(),
        (_, Some(path)) if !path.is_empty() => read_key_file(path).await?,
        _ => return Err(Error::new("No Google service account key configured")),
    };
    let parsed = js::parse(&raw).map_err(|m| {
        Error::new(format!(
            "Service account key is not valid JSON: SyntaxError: {m}"
        ))
    })?;
    if parsed.is_null() {
        return Err(Error::null_read("client_email"));
    }
    let client_email = js::prop(&parsed, "client_email");
    let private_key = js::prop(&parsed, "private_key");
    if !js::truthy(client_email) || !js::truthy(private_key) {
        return Err(Error::new(
            "Service account key JSON is missing client_email or private_key",
        ));
    }
    Ok(Key {
        client_email: client_email.cloned().unwrap_or(Value::Null),
        private_key: private_key.cloned().unwrap_or(Value::Null),
        private_key_id: js::prop(&parsed, "private_key_id").cloned(),
    })
}

fn key_pair(private_key: &Value) -> Result<RsaKeyPair> {
    let pem = match private_key {
        Value::String(s) if s.starts_with(PKCS8_HEADER) => s,
        _ => {
            return Err(Error::named(
                "TypeError",
                "\"pkcs8\" must be PKCS#8 formatted string",
            ))
        }
    };
    let invalid = || Error::named("DataError", "Invalid keyData");
    let body: String = pem
        .replace(PKCS8_HEADER, "")
        .replace(PKCS8_FOOTER, "")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let der = STANDARD.decode(body).map_err(|_| invalid())?;
    RsaKeyPair::from_pkcs8(&der).map_err(|_| invalid())
}

fn assertion(key: &Key, now: f64) -> Result<String> {
    let pair = key_pair(&key.private_key)?;
    let mut header = Map::new();
    header.insert("alg".into(), json!("RS256"));
    header.insert("typ".into(), json!("JWT"));
    if let Some(kid) = key.private_key_id.as_ref().filter(|v| js::truthy(Some(v))) {
        header.insert("kid".into(), kid.clone());
    }
    let now = now as i64;
    let claims = json!({
        "scope": SCOPES,
        "iss": key.client_email,
        "aud": TOKEN_URL,
        "iat": now,
        "exp": now + 3600,
    });
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(js::stringify(&Value::Object(header))),
        URL_SAFE_NO_PAD.encode(js::stringify(&claims))
    );
    let mut signature = vec![0; pair.public().modulus_len()];
    pair.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        input.as_bytes(),
        &mut signature,
    )
    .map_err(|_| Error::new("Failed to sign the service account assertion"))?;
    Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)))
}
