use crate::gsc::auth::{KeySource, TokenProvider};
use crate::gsc::client::{
    Auth, GscClient, CRUX_BASE_URL, PAGESPEED_BASE_URL, SEARCHCONSOLE_BASE_URL, WEBMASTERS_BASE_URL,
};
use crate::gsc::system_clock;
use crate::js;
use crate::registry::{Ctx, CtxInner, WebVitals};
use std::sync::Arc;
use std::time::Duration;

const MISSING_KEY: &str = "One of GOOGLE_SERVICE_ACCOUNT_KEY / GOOGLE_SERVICE_ACCOUNT_KEY_PATH is required. Create a service account in Google Cloud Console, enable the Search Console API, download its JSON key, and add the service account's email as a user on the property under Search Console > Settings > Users and permissions.";

#[derive(Clone, Debug)]
pub struct Config {
    pub service_account_key: Option<String>,
    pub service_account_key_path: Option<String>,
    pub site_url: Option<String>,
    pub api_key: Option<String>,
    pub allow_destructive: bool,
}

fn trimmed(value: Option<String>) -> Option<String> {
    value
        .map(|v| js::trim(&v).to_string())
        .filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let service_account_key = get("GOOGLE_SERVICE_ACCOUNT_KEY").filter(|v| !v.is_empty());
        let service_account_key_path = trimmed(get("GOOGLE_SERVICE_ACCOUNT_KEY_PATH"));
        let allow = get("GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE").unwrap_or_default();
        let allow = js::trim(&allow).to_ascii_lowercase();
        let has_key = service_account_key
            .as_deref()
            .is_some_and(|k| !js::trim(k).is_empty());
        if !has_key && service_account_key_path.is_none() {
            return Err(MISSING_KEY.into());
        }
        Ok(Self {
            service_account_key,
            service_account_key_path,
            site_url: trimmed(get("GOOGLE_SEARCH_CONSOLE_SITE_URL")),
            api_key: trimmed(get("GOOGLE_API_KEY")),
            allow_destructive: matches!(allow.as_str(), "1" | "true" | "yes"),
        })
    }

    pub fn ctx(&self) -> Ctx {
        let provider = Arc::new(TokenProvider::new(KeySource {
            inline: self.service_account_key.clone(),
            path: self.service_account_key_path.clone(),
        }));
        Ctx::new(CtxInner {
            client: GscClient::new(WEBMASTERS_BASE_URL, Auth::ServiceAccount(provider.clone())),
            inspection: GscClient::new(SEARCHCONSOLE_BASE_URL, Auth::ServiceAccount(provider)),
            web_vitals: self.api_key.as_ref().map(|key| WebVitals {
                crux: GscClient::with_timeout(
                    CRUX_BASE_URL,
                    Auth::ApiKey(key.clone()),
                    Duration::from_millis(30000),
                ),
                pagespeed: GscClient::with_timeout(
                    PAGESPEED_BASE_URL,
                    Auth::ApiKey(key.clone()),
                    Duration::from_millis(120000),
                ),
            }),
            site_url: self.site_url.clone(),
            clock: system_clock(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn load(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| map.get(k).cloned())
    }

    const PATH: (&str, &str) = (
        "GOOGLE_SERVICE_ACCOUNT_KEY_PATH",
        "/tmp/service-account.json",
    );

    #[test]
    fn fails_without_a_service_account_key() {
        let e = load(&[]).unwrap_err();
        assert!(e.starts_with(
            "One of GOOGLE_SERVICE_ACCOUNT_KEY / GOOGLE_SERVICE_ACCOUNT_KEY_PATH is required."
        ));
        assert!(load(&[
            ("GOOGLE_SERVICE_ACCOUNT_KEY", "  "),
            ("GOOGLE_SERVICE_ACCOUNT_KEY_PATH", " ")
        ])
        .is_err());
    }

    #[test]
    fn accepts_an_inline_key_and_builds_both_clients() {
        let c = load(&[(
            "GOOGLE_SERVICE_ACCOUNT_KEY",
            r#"{"client_email":"a@b.c","private_key":"k"}"#,
        )])
        .unwrap();
        let ctx = c.ctx();
        assert_eq!(
            ctx.client.base_url,
            "https://www.googleapis.com/webmasters/v3"
        );
        assert_eq!(
            ctx.inspection.base_url,
            "https://searchconsole.googleapis.com/v1"
        );
    }

    #[test]
    fn accepts_a_key_path_and_an_optional_default_site() {
        let c = load(&[
            PATH,
            ("GOOGLE_SEARCH_CONSOLE_SITE_URL", " sc-domain:example.com "),
        ])
        .unwrap();
        assert_eq!(c.site_url.as_deref(), Some("sc-domain:example.com"));
        assert_eq!(
            c.service_account_key_path.as_deref(),
            Some("/tmp/service-account.json")
        );
        assert_eq!(load(&[PATH]).unwrap().site_url, None);
    }

    #[test]
    fn enables_destructive_tools_only_for_1_true_and_yes() {
        assert!(!load(&[PATH]).unwrap().allow_destructive);
        for value in ["1", "true", "TRUE", "yes", " Yes "] {
            let c = load(&[PATH, ("GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE", value)]).unwrap();
            assert!(c.allow_destructive, "{value}");
        }
        for value in ["0", "false", "on", "yes please"] {
            let c = load(&[PATH, ("GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE", value)]).unwrap();
            assert!(!c.allow_destructive, "{value}");
        }
    }

    #[test]
    fn builds_the_web_vitals_clients_only_with_an_api_key() {
        assert!(load(&[PATH]).unwrap().ctx().web_vitals.is_none());
        let ctx = load(&[PATH, ("GOOGLE_API_KEY", "k")]).unwrap().ctx();
        let wv = ctx.web_vitals.as_ref().unwrap();
        assert_eq!(wv.crux.base_url, "https://chromeuxreport.googleapis.com/v1");
        assert_eq!(wv.crux.timeout, Duration::from_millis(30000));
        assert_eq!(
            wv.pagespeed.base_url,
            "https://pagespeedonline.googleapis.com/pagespeedonline/v5"
        );
        assert_eq!(wv.pagespeed.timeout, Duration::from_millis(120000));
    }
}
