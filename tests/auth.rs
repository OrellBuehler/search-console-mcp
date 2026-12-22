mod common;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use search_console_mcp::gsc::auth::{KeySource, TokenProvider, SCOPES, TOKEN_URL};
use search_console_mcp::gsc::Clock;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const PEM: &str = include_str!("fixtures/test-key.pem");

fn key_json() -> String {
    json!({
        "type": "service_account",
        "client_email": "bot@example.iam.gserviceaccount.com",
        "private_key": PEM,
        "private_key_id": "key-1"
    })
    .to_string()
}

fn inline(key: &str) -> KeySource {
    KeySource {
        inline: Some(key.into()),
        path: None,
    }
}

async fn token_server(token: &str, expires_in: u64) -> MockServer {
    let server = MockServer::start().await;
    mount(&server, token, expires_in).await;
    server
}

async fn mount(server: &MockServer, token: &str, expires_in: u64) {
    server.reset().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"access_token": token, "expires_in": expires_in})),
        )
        .mount(server)
        .await;
}

fn provider(source: KeySource, server: &MockServer, clock: Clock) -> TokenProvider {
    TokenProvider::with(source, &format!("{}/token", server.uri()), clock)
}

fn form(r: &Request) -> Vec<(String, String)> {
    url::form_urlencoded::parse(&r.body).into_owned().collect()
}

fn decode(part: &str) -> Value {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
}

#[tokio::test]
async fn signs_an_rs256_assertion_and_exchanges_it_for_an_access_token() {
    let server = token_server("ya29.token", 3600).await;
    let p = provider(inline(&key_json()), &server, common::fixed_clock());
    assert_eq!(p.token().await.unwrap(), "ya29.token");

    let r = server.received_requests().await.unwrap().swap_remove(0);
    assert_eq!(r.method.as_str(), "POST");
    assert_eq!(
        common::header(&r, "content-type"),
        Some("application/x-www-form-urlencoded")
    );
    let fields = form(&r);
    assert_eq!(fields[0].0, "grant_type");
    assert_eq!(fields[0].1, "urn:ietf:params:oauth:grant-type:jwt-bearer");
    assert_eq!(fields[1].0, "assertion");
    let parts: Vec<&str> = fields[1].1.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(
        String::from_utf8(URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap(),
        r#"{"alg":"RS256","typ":"JWT","kid":"key-1"}"#
    );
    let iat = (common::NOW / 1000.0) as i64;
    assert_eq!(
        String::from_utf8(URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap(),
        format!(
            r#"{{"scope":"{SCOPES}","iss":"bot@example.iam.gserviceaccount.com","aud":"{TOKEN_URL}","iat":{iat},"exp":{}}}"#,
            iat + 3600
        )
    );
    let claims = decode(parts[1]);
    assert_eq!(claims["aud"], "https://oauth2.googleapis.com/token");

    let der: String = PEM.lines().filter(|l| !l.starts_with("-----")).collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(der)
        .unwrap();
    let pair = ring::signature::RsaKeyPair::from_pkcs8(&der).unwrap();
    let public = ring::signature::UnparsedPublicKey::new(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        pair.public().as_ref().to_vec(),
    );
    public
        .verify(
            format!("{}.{}", parts[0], parts[1]).as_bytes(),
            &URL_SAFE_NO_PAD.decode(parts[2]).unwrap(),
        )
        .unwrap();
}

#[test]
fn requests_the_webmasters_scope() {
    assert_eq!(SCOPES, "https://www.googleapis.com/auth/webmasters");
}

#[tokio::test]
async fn caches_the_token_until_close_to_expiry() {
    let server = token_server("tok-1", 3600).await;
    let now = Arc::new(AtomicU64::new(1_700_000_000_000));
    let clock_now = now.clone();
    let clock: Clock = Arc::new(move || clock_now.load(Ordering::SeqCst) as f64);
    let p = provider(inline(&key_json()), &server, clock);

    assert_eq!(p.token().await.unwrap(), "tok-1");
    now.fetch_add(1000 * 1000, Ordering::SeqCst);
    assert_eq!(p.token().await.unwrap(), "tok-1");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    now.fetch_add(2600 * 1000, Ordering::SeqCst);
    mount(&server, "tok-2", 3600).await;
    assert_eq!(p.token().await.unwrap(), "tok-2");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn reads_the_key_from_a_file_path() {
    let path = std::env::temp_dir().join(format!("gsc-test-key-{}.json", std::process::id()));
    std::fs::write(&path, key_json()).unwrap();
    let server = token_server("tok-file", 3600).await;
    let source = KeySource {
        inline: Some("  ".into()),
        path: Some(path.to_string_lossy().into_owned()),
    };
    let p = provider(source, &server, common::fixed_clock());
    let token = p.token().await;
    std::fs::remove_file(&path).unwrap();
    assert_eq!(token.unwrap(), "tok-file");
}

async fn failure(source: KeySource) -> String {
    let server = MockServer::start().await;
    provider(source, &server, common::fixed_clock())
        .token()
        .await
        .unwrap_err()
        .to_string()
}

#[tokio::test]
async fn reports_key_problems_like_the_original() {
    assert_eq!(
        failure(inline("not json")).await,
        "Error: Service account key is not valid JSON: SyntaxError: Unexpected token 'o', \"not json\" is not valid JSON"
    );
    assert_eq!(
        failure(inline(r#"{"client_email":"a@b.c"}"#)).await,
        "Error: Service account key JSON is missing client_email or private_key"
    );
    assert_eq!(
        failure(KeySource::default()).await,
        "Error: No Google service account key configured"
    );
    assert_eq!(
        failure(inline("null")).await,
        "TypeError: Cannot read properties of null (reading 'client_email')"
    );
    assert_eq!(
        failure(KeySource {
            inline: None,
            path: Some("/nonexistent/key.json".into())
        })
        .await,
        "Error: ENOENT: no such file or directory, open '/nonexistent/key.json'"
    );
    assert_eq!(
        failure(inline(r#"{"client_email":"a@b.c","private_key":"k"}"#)).await,
        "TypeError: \"pkcs8\" must be PKCS#8 formatted string"
    );
    assert_eq!(
        failure(inline(
            r#"{"client_email":"a@b.c","private_key":"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"}"#
        ))
        .await,
        "DataError: Invalid keyData"
    );
}

#[tokio::test]
async fn surfaces_token_exchange_failures() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(400).set_body_string("invalid_grant"))
        .mount(&server)
        .await;
    let p = provider(inline(&key_json()), &server, common::fixed_clock());
    assert_eq!(
        p.token().await.unwrap_err().to_string(),
        "Error: Google token exchange failed: 400 Bad Request: invalid_grant"
    );
    server.reset().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"expires_in": 1})))
        .mount(&server)
        .await;
    assert_eq!(
        p.token().await.unwrap_err().to_string(),
        "Error: Google token exchange returned no access_token"
    );
}

#[tokio::test]
async fn does_not_resend_the_assertion_to_a_redirect_target() {
    let elsewhere = MockServer::start().await;
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(307).insert_header("location", elsewhere.uri()))
        .mount(&server)
        .await;
    let p = provider(inline(&key_json()), &server, common::fixed_clock());
    assert_eq!(
        p.token().await.unwrap_err().to_string(),
        "Error: Google token exchange failed: 307 Temporary Redirect: "
    );
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}
