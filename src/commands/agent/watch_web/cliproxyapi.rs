use std::env;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;

use crate::commands::agent::usage::model::{
    CliproxyApiAccount, CliproxyApiQuota, CliproxyApiQuotaWindow, CliproxyApiUsage,
};

const URL_ENV: &str = "ARMYKNIFE_CLIPROXYAPI_URL";
const API_KEY_ENV: &str = "ARMYKNIFE_CLIPROXYAPI_API_KEY";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const CREDENTIALS_PATH: &str = "/v8/management/credentials";

#[derive(Clone)]
pub(super) enum Source {
    Disabled,
    ConfigurationError(String),
    Configured {
        endpoint: String,
        api_key: String,
        client: reqwest::Client,
    },
}

impl Source {
    pub(super) fn from_env() -> Self {
        Self::from_values(env::var(URL_ENV).ok(), env::var(API_KEY_ENV).ok())
    }

    fn from_values(base_url: Option<String>, api_key: Option<String>) -> Self {
        match (base_url, api_key) {
            (None, None) => Self::Disabled,
            (Some(base_url), Some(api_key)) if !base_url.is_empty() && !api_key.is_empty() => {
                let client = reqwest::Client::builder()
                    .timeout(REQUEST_TIMEOUT)
                    .redirect(reqwest::redirect::Policy::none())
                    .build();
                match client {
                    Ok(client) => Self::Configured {
                        endpoint: format!("{}{}", base_url.trim_end_matches('/'), CREDENTIALS_PATH),
                        api_key,
                        client,
                    },
                    Err(_) => Self::ConfigurationError(
                        "CLIProxyAPI client could not be created".to_owned(),
                    ),
                }
            }
            (Some(_), Some(_)) => Self::ConfigurationError(format!(
                "{URL_ENV} and {API_KEY_ENV} must both be non-empty"
            )),
            _ => Self::ConfigurationError(format!("{URL_ENV} and {API_KEY_ENV} must both be set")),
        }
    }

    pub(super) async fn load(&self) -> Option<CliproxyApiUsage> {
        match self {
            Self::Disabled => None,
            Self::ConfigurationError(error) => Some(failure(error.clone())),
            Self::Configured {
                endpoint,
                api_key,
                client,
            } => Some(
                fetch(client, endpoint, api_key)
                    .await
                    .unwrap_or_else(failure),
            ),
        }
    }
}

async fn fetch(
    client: &reqwest::Client,
    endpoint: &str,
    api_key: &str,
) -> Result<CliproxyApiUsage, String> {
    let response = client
        .get(endpoint)
        .bearer_auth(api_key)
        .send()
        .await
        .map_err(|_| "CLIProxyAPI request failed".to_owned())?;
    if !response.status().is_success() {
        return Err(format!(
            "CLIProxyAPI returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let response = response
        .json::<CredentialsResponse>()
        .await
        .map_err(|_| "CLIProxyAPI response could not be read".to_owned())?;
    Ok(CliproxyApiUsage {
        accounts: response
            .files
            .into_iter()
            .filter(|file| file.provider.eq_ignore_ascii_case("claude"))
            .map(CredentialFile::into_account)
            .collect(),
        error: None,
    })
}

#[derive(Deserialize)]
struct CredentialsResponse {
    files: Vec<CredentialFile>,
}

#[derive(Deserialize)]
struct CredentialFile {
    #[serde(default)]
    id: String,
    label: Option<String>,
    #[serde(default)]
    provider: String,
    status: Option<String>,
    status_message: Option<String>,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    unavailable: bool,
    next_retry_after: Option<Value>,
    cooldowns: Option<Value>,
    quota: Option<QuotaObservation>,
}

impl CredentialFile {
    fn into_account(self) -> CliproxyApiAccount {
        let quota = self.quota.unwrap_or_default();
        CliproxyApiAccount {
            id: self.id,
            label: self.label,
            status: self.status,
            status_message: self.status_message,
            disabled: self.disabled,
            unavailable: self.unavailable,
            next_retry_after: self.next_retry_after,
            cooldowns: self.cooldowns,
            quota: CliproxyApiQuota {
                observed_at: quota.observed_at,
                five_hour: quota.window("5h"),
                seven_day: quota.window("7d"),
            },
        }
    }
}

#[derive(Default, Deserialize)]
struct QuotaObservation {
    observed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    signals: std::collections::HashMap<String, String>,
}

impl QuotaObservation {
    fn window(&self, name: &str) -> CliproxyApiQuotaWindow {
        let signal = |kind: &str| {
            self.signals.iter().find_map(|(key, value)| {
                key.eq_ignore_ascii_case(&format!("anthropic-ratelimit-unified-{name}-{kind}"))
                    .then_some(value.as_str())
            })
        };
        let used_percentage = signal("utilization")
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| (0.0..=1.0).contains(value))
            .map(|value| value * 100.0);
        CliproxyApiQuotaWindow {
            status: signal("status").map(str::to_owned),
            used_percentage,
            resets_at: signal("reset").and_then(parse_reset_time),
        }
    }
}

fn parse_reset_time(value: &str) -> Option<i64> {
    value.parse::<i64>().ok().or_else(|| {
        DateTime::parse_from_rfc3339(value)
            .ok()
            .map(|date| date.timestamp())
    })
}

fn failure(error: String) -> CliproxyApiUsage {
    CliproxyApiUsage {
        accounts: Vec::new(),
        error: Some(error),
    }
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use rstest::rstest;

    use super::Source;
    use crate::commands::agent::usage::model::{
        CliproxyApiAccount, CliproxyApiQuota, CliproxyApiQuotaWindow, CliproxyApiUsage,
        EngineQuotas, UsageResponse,
    };

    #[tokio::test]
    async fn maps_claude_account_quota_with_normalized_signal_names_and_unix_resets() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v8/management/credentials"))
            .and(header("authorization", "Bearer synthetic-secret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "observed_at": "2032-01-03T04:05:06Z",
                "files": [{
                    "id": "fixture-account",
                    "label": "Primary",
                    "provider": "claude",
                    "status": "active",
                    "status_message": "ready",
                    "disabled": false,
                    "unavailable": false,
                    "next_retry_after": null,
                    "cooldowns": [],
                    "quota": {
                        "observed_at": "2032-01-03T04:05:00Z",
                        "signals": {
                            "Anthropic-Ratelimit-Unified-5h-Utilization": "0.42",
                            "Anthropic-Ratelimit-Unified-5h-Reset": "1956719100",
                            "Anthropic-Ratelimit-Unified-5h-Status": "allowed",
                            "Anthropic-Ratelimit-Unified-7d-Utilization": "0.68",
                            "Anthropic-Ratelimit-Unified-7d-Reset": "1956870300",
                            "Anthropic-Ratelimit-Unified-7d-Status": "allowed"
                        }
                    }
                }, {
                    "id": "fixture-account-pending",
                    "label": "Pending",
                    "provider": "claude",
                    "status": "error",
                    "status_message": "weekly quota exhausted",
                    "disabled": false,
                    "unavailable": true,
                    "next_retry_after": "1956719400",
                    "cooldowns": [{"reason": "weekly quota", "retry_at": "1956719400"}],
                    "quota": {
                        "observed_at": "2032-01-03T03:05:00Z",
                        "signals": {
                            "Anthropic-Ratelimit-Unified-7d-Utilization": "1.0",
                            "Anthropic-Ratelimit-Unified-7d-Reset": "1956870300",
                            "Anthropic-Ratelimit-Unified-7d-Status": "rejected"
                        }
                    }
                }, {
                    "id": "fixture-other-provider",
                    "provider": "codex"
                }]
            })))
            .expect(1)
            .mount(&server)
            .await;

        let usage = Source::from_values(Some(server.uri()), Some("synthetic-secret".to_owned()))
            .load()
            .await
            .expect("configured source should return quota data");

        assert_eq!(
            usage,
            CliproxyApiUsage {
                accounts: vec![
                    CliproxyApiAccount {
                        id: "fixture-account".to_owned(),
                        label: Some("Primary".to_owned()),
                        status: Some("active".to_owned()),
                        status_message: Some("ready".to_owned()),
                        disabled: false,
                        unavailable: false,
                        next_retry_after: None,
                        cooldowns: Some(json!([])),
                        quota: CliproxyApiQuota {
                            observed_at: Some(
                                DateTime::parse_from_rfc3339("2032-01-03T04:05:00Z")
                                    .expect("fixture timestamp should parse")
                                    .to_utc(),
                            ),
                            five_hour: CliproxyApiQuotaWindow {
                                status: Some("allowed".to_owned()),
                                used_percentage: Some(42.0),
                                resets_at: Some(1_956_719_100),
                            },
                            seven_day: CliproxyApiQuotaWindow {
                                status: Some("allowed".to_owned()),
                                used_percentage: Some(68.0),
                                resets_at: Some(1_956_870_300),
                            },
                        },
                    },
                    CliproxyApiAccount {
                        id: "fixture-account-pending".to_owned(),
                        label: Some("Pending".to_owned()),
                        status: Some("error".to_owned()),
                        status_message: Some("weekly quota exhausted".to_owned()),
                        disabled: false,
                        unavailable: true,
                        next_retry_after: Some(json!("1956719400")),
                        cooldowns: Some(
                            json!([{"reason": "weekly quota", "retry_at": "1956719400"}])
                        ),
                        quota: CliproxyApiQuota {
                            observed_at: Some(
                                DateTime::parse_from_rfc3339("2032-01-03T03:05:00Z")
                                    .expect("fixture timestamp should parse")
                                    .to_utc(),
                            ),
                            five_hour: CliproxyApiQuotaWindow {
                                status: None,
                                used_percentage: None,
                                resets_at: None,
                            },
                            seven_day: CliproxyApiQuotaWindow {
                                status: Some("rejected".to_owned()),
                                used_percentage: Some(100.0),
                                resets_at: Some(1_956_870_300),
                            },
                        },
                    }
                ],
                error: None,
            },
        );
    }

    #[tokio::test]
    async fn keeps_proxy_api_key_out_of_usage_response() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v8/management/credentials"))
            .and(header("authorization", "Bearer synthetic-secret"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": []})))
            .expect(1)
            .mount(&server)
            .await;

        let cli_proxy_api =
            Source::from_values(Some(server.uri()), Some("synthetic-secret".to_owned()))
                .load()
                .await;
        let serialized = serde_json::to_value(UsageResponse {
            sessions: Vec::new(),
            quotas: EngineQuotas::default(),
            cli_proxy_api,
        })
        .expect("usage response should serialize");

        assert_eq!(
            serialized,
            json!({
                "sessions": [],
                "quotas": {"claude": null, "codex": null},
                "cliProxyApi": {"accounts": [], "error": null}
            }),
        );
    }

    #[rstest]
    #[case::zero("0.0", Some(0.0))]
    #[case::one("1.0", Some(100.0))]
    #[case::out_of_range("42", None)]
    #[case::invalid("unknown", None)]
    fn parses_utilization_fraction(#[case] raw: &str, #[case] expected_percentage: Option<f64>) {
        let observation = super::QuotaObservation {
            observed_at: None,
            signals: std::collections::HashMap::from([(
                "Anthropic-Ratelimit-Unified-5h-Utilization".to_owned(),
                raw.to_owned(),
            )]),
        };

        assert_eq!(
            observation.window("5h"),
            CliproxyApiQuotaWindow {
                status: None,
                used_percentage: expected_percentage,
                resets_at: None,
            },
        );
    }

    #[tokio::test]
    async fn reports_authentication_failure_without_leaking_the_configured_url() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v8/management/credentials"))
            .respond_with(ResponseTemplate::new(401))
            .expect(1)
            .mount(&server)
            .await;

        let usage = Source::from_values(Some(server.uri()), Some("synthetic-secret".to_owned()))
            .load()
            .await;
        assert_eq!(
            usage,
            Some(CliproxyApiUsage {
                accounts: Vec::new(),
                error: Some("CLIProxyAPI returned HTTP 401".to_owned()),
            }),
        );
    }

    #[rstest]
    #[case::both_absent(None, None, None)]
    #[case::url_only(
        Some("fixture-base"),
        None,
        Some("ARMYKNIFE_CLIPROXYAPI_URL and ARMYKNIFE_CLIPROXYAPI_API_KEY must both be set")
    )]
    #[case::api_key_only(
        None,
        Some("fixture-key"),
        Some("ARMYKNIFE_CLIPROXYAPI_URL and ARMYKNIFE_CLIPROXYAPI_API_KEY must both be set")
    )]
    #[case::empty_url(
        Some(""),
        Some("fixture-key"),
        Some("ARMYKNIFE_CLIPROXYAPI_URL and ARMYKNIFE_CLIPROXYAPI_API_KEY must both be non-empty")
    )]
    #[case::empty_key(
        Some("fixture-base"),
        Some(""),
        Some("ARMYKNIFE_CLIPROXYAPI_URL and ARMYKNIFE_CLIPROXYAPI_API_KEY must both be non-empty")
    )]
    #[tokio::test]
    async fn proxy_source_configuration(
        #[case] base_url: Option<&str>,
        #[case] api_key: Option<&str>,
        #[case] expected_error: Option<&str>,
    ) {
        let source =
            super::Source::from_values(base_url.map(str::to_owned), api_key.map(str::to_owned));
        let expected = expected_error.map(|error| CliproxyApiUsage {
            accounts: Vec::new(),
            error: Some(error.to_owned()),
        });
        assert_eq!(source.load().await, expected);
    }
}
