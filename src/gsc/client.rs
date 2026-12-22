use crate::error::{Error, Result};
use crate::gsc::auth::TokenProvider;
use crate::js;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{redirect, Method};
use serde_json::{Map, Value};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::time::{timeout_at, Instant};
use url::Url;

pub const WEBMASTERS_BASE_URL: &str = "https://www.googleapis.com/webmasters/v3";
pub const SEARCHCONSOLE_BASE_URL: &str = "https://searchconsole.googleapis.com/v1";
pub const CRUX_BASE_URL: &str = "https://chromeuxreport.googleapis.com/v1";
pub const PAGESPEED_BASE_URL: &str = "https://pagespeedonline.googleapis.com/pagespeedonline/v5";

pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(30000);

#[derive(Default)]
pub struct Http(OnceLock<reqwest::Client>);

impl Http {
    pub fn client(&self) -> Result<&reqwest::Client> {
        if let Some(client) = self.0.get() {
            return Ok(client);
        }
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|e| client_error(&e))?;
        Ok(self.0.get_or_init(|| client))
    }
}

fn client_error(error: &dyn std::error::Error) -> Error {
    let mut cause = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    Error::new(format!(
        "Could not create the HTTPS client: {cause}. Install the system's CA certificates or point SSL_CERT_FILE at a CA bundle."
    ))
}

#[derive(Clone)]
pub enum Auth {
    ServiceAccount(Arc<TokenProvider>),
    Bearer(String),
    ApiKey(String),
}

#[derive(Clone)]
pub struct GscClient {
    pub base_url: String,
    pub timeout: Duration,
    auth: Auth,
    http: Arc<Http>,
}

impl GscClient {
    pub fn new(base_url: &str, auth: Auth) -> Self {
        Self::with_timeout(base_url, auth, DEFAULT_TIMEOUT)
    }

    pub fn with_timeout(base_url: &str, auth: Auth, timeout: Duration) -> Self {
        Self {
            base_url: base_url.to_string(),
            timeout,
            auth,
            http: Arc::new(Http::default()),
        }
    }

    pub fn url(&self, path: &str, params: &[(&str, Option<&str>)]) -> Result<String> {
        let route = path.split('?').next().unwrap_or(path);
        if route.split('/').any(|s| s == "." || s == "..") {
            return Err(Error::new(
                "'.' and '..' are not valid site or sitemap URLs",
            ));
        }
        let full = if path.starts_with("http") {
            path.to_string()
        } else {
            format!("{}{}", self.base_url, path)
        };
        let mut url = Url::parse(&full).map_err(|_| Error::named("TypeError", "Invalid URL"))?;
        let present: Vec<(&str, &str)> = params
            .iter()
            .filter_map(|(k, v)| v.map(|v| (*k, v)))
            .collect();
        if !present.is_empty() {
            let mut query = url.query_pairs_mut();
            for (k, v) in present {
                query.append_pair(k, v);
            }
        }
        Ok(url.to_string())
    }

    pub async fn get(&self, path: &str, params: &[(&str, Option<&str>)]) -> Result<Value> {
        let url = self.url(path, params)?;
        let (res, deadline) = self.request(Method::GET, &url, None).await?;
        parse_json(&read_text(res, deadline).await?)
    }

    pub async fn post(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        let url = self.url(path, &[])?;
        let (res, deadline) = self.request(Method::POST, &url, body).await?;
        parse_maybe_empty(&read_text(res, deadline).await?)
    }

    pub async fn put(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        let url = self.url(path, &[])?;
        let (res, deadline) = self.request(Method::PUT, &url, body).await?;
        parse_maybe_empty(&read_text(res, deadline).await?)
    }

    pub async fn del(&self, path: &str) -> Result<()> {
        let url = self.url(path, &[])?;
        self.request(Method::DELETE, &url, None).await?;
        Ok(())
    }

    async fn credential(&self) -> Result<String> {
        match &self.auth {
            Auth::ServiceAccount(provider) => provider.token().await,
            Auth::Bearer(token) | Auth::ApiKey(token) => Ok(token.clone()),
        }
    }

    async fn request(
        &self,
        method: Method,
        url: &str,
        body: Option<&Value>,
    ) -> Result<(reqwest::Response, Instant)> {
        let credential = self.credential().await?;
        let deadline = Instant::now() + self.timeout;
        let mut builder = self.http.client()?.request(method, url);
        builder = match &self.auth {
            Auth::ApiKey(_) => builder.header("X-Goog-Api-Key", credential),
            _ => builder.header(AUTHORIZATION, format!("Bearer {credential}")),
        };
        builder = builder.header(ACCEPT, "application/json");
        if let Some(body) = body {
            builder = builder
                .header(CONTENT_TYPE, "application/json")
                .body(js::stringify(body));
        }
        let res = match timeout_at(deadline, builder.send()).await {
            Err(_) => {
                return Err(Error::new(format!(
                    "Search Console request timed out after {}ms",
                    self.timeout.as_millis()
                )))
            }
            Ok(Err(_)) => return Err(Error::named("TypeError", "fetch failed")),
            Ok(Ok(res)) => res,
        };
        if !res.status().is_success() {
            let status = res.status();
            let text = read_text(res, deadline).await?;
            return Err(Error::new(format!(
                "{} {}: {}",
                status.as_u16(),
                status.canonical_reason().unwrap_or(""),
                text
            )));
        }
        Ok((res, deadline))
    }
}

pub async fn read_text(res: reqwest::Response, deadline: Instant) -> Result<String> {
    match timeout_at(deadline, res.bytes()).await {
        Err(_) => Err(Error::named(
            "TimeoutError",
            "The operation was aborted due to timeout",
        )),
        Ok(Err(_)) => Err(Error::named("TypeError", "terminated")),
        Ok(Ok(bytes)) => {
            let text = String::from_utf8_lossy(&bytes);
            Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
        }
    }
}

pub fn parse_json(text: &str) -> Result<Value> {
    js::parse(text).map_err(|m| Error::named("SyntaxError", m))
}

fn parse_maybe_empty(text: &str) -> Result<Value> {
    if text.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    parse_json(text)
}
