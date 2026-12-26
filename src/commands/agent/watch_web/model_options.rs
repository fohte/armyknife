use std::sync::Arc;

use anyhow::Context;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use super::claude_defaults::{self, ClaudeDefaults};
use crate::commands::agent::codex_steer::Client as CodexClient;
use crate::commands::agent::types::{Engine, ReasoningEffort};
use crate::shared::config::{ResolvedLaunchOptions, load_config};

const CLAUDE_MODELS: [(&str, &str); 4] = [
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
    ("fable", "Fable"),
];

pub(super) fn router() -> Router {
    router_with_source(Arc::new(LiveModelOptionsSource))
}

fn router_with_source(source: Arc<dyn ModelOptionsSource>) -> Router {
    Router::new()
        .route("/model-options", get(model_options))
        .with_state(ModelOptionsState { source })
}

#[derive(Clone)]
struct ModelOptionsState {
    source: Arc<dyn ModelOptionsSource>,
}

trait ModelOptionsSource: Send + Sync {
    fn load(&self, engine: Engine) -> anyhow::Result<ModelOptionsResponse>;
}

struct LiveModelOptionsSource;

impl ModelOptionsSource for LiveModelOptionsSource {
    fn load(&self, engine: Engine) -> anyhow::Result<ModelOptionsResponse> {
        match engine {
            Engine::Claude => Ok(claude_options(claude_defaults::query(
                &CLAUDE_MODELS.map(|(id, _)| id),
            ))),
            Engine::Codex => {
                let resolved =
                    load_config()?
                        .agent
                        .resolve_launch_options(None, Some(engine), None, None);
                codex_options(load_codex_model_list()?, resolved)
            }
        }
    }
}

fn load_codex_model_list() -> anyhow::Result<serde_json::Value> {
    load_model_list_with_fallback(
        || {
            let mut client = CodexClient::connect()?;
            client.list_models()
        },
        crate::commands::agent::watch_web::codex_model_catalog::list_models,
    )
}

fn load_model_list_with_fallback(
    persistent: impl FnOnce() -> anyhow::Result<serde_json::Value>,
    temporary: impl FnOnce() -> anyhow::Result<serde_json::Value>,
) -> anyhow::Result<serde_json::Value> {
    match persistent() {
        Ok(response) => Ok(response),
        Err(error) => temporary()
            .with_context(|| format!("persistent Codex app-server request failed: {error:#}")),
    }
}

#[derive(Debug, Deserialize)]
struct ModelOptionsQuery {
    engine: Engine,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct ModelOptionsResponse {
    default_model: Option<String>,
    default_effort: Option<String>,
    models: Vec<ModelOption>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct ModelOption {
    id: String,
    label: String,
    default_effort: Option<String>,
    efforts: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexModelList {
    data: Vec<CodexModel>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexModel {
    model: String,
    display_name: String,
    hidden: bool,
    supported_reasoning_efforts: Vec<CodexReasoningEffort>,
    default_reasoning_effort: String,
    is_default: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexReasoningEffort {
    reasoning_effort: String,
}

async fn model_options(
    State(state): State<ModelOptionsState>,
    Query(query): Query<ModelOptionsQuery>,
) -> Result<Json<ModelOptionsResponse>, StatusCode> {
    let source = state.source;
    tokio::task::spawn_blocking(move || source.load(query.engine))
        .await
        .map_err(|error| {
            tracing::warn!(%error, "model options task failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .map(Json)
        .map_err(|error| {
            tracing::warn!(%error, "failed to load model options");
            StatusCode::SERVICE_UNAVAILABLE
        })
}

fn claude_options(defaults: ClaudeDefaults) -> ModelOptionsResponse {
    let effort =
        |effort: &Option<String>| effort.as_deref().and_then(known_effort).map(str::to_string);
    // Claude Code reports full model IDs, while the list offers aliases.
    let default_model = defaults.default.as_ref().map(|default| {
        CLAUDE_MODELS
            .iter()
            .map(|(id, _)| *id)
            .find(|id| {
                defaults
                    .by_alias
                    .get(id)
                    .is_some_and(|applied| applied.model == default.model)
            })
            .map_or_else(|| default.model.clone(), str::to_string)
    });
    let models = CLAUDE_MODELS
        .iter()
        .map(|(id, label)| ModelOption {
            id: id.to_string(),
            label: label.to_string(),
            default_effort: defaults
                .by_alias
                .get(id)
                .and_then(|applied| effort(&applied.effort)),
            efforts: ReasoningEffort::value_variants()
                .iter()
                .filter(|effort| effort.is_supported_by(Engine::Claude))
                .map(|effort| effort.as_str().to_string())
                .collect(),
        })
        .collect();
    ModelOptionsResponse {
        default_model,
        default_effort: defaults
            .default
            .as_ref()
            .and_then(|default| effort(&default.effort)),
        models,
    }
}

fn codex_options(
    response: serde_json::Value,
    resolved: ResolvedLaunchOptions,
) -> anyhow::Result<ModelOptionsResponse> {
    let model_list: CodexModelList = serde_json::from_value(response)?;
    let catalog_default_model = model_list
        .data
        .iter()
        .find(|model| model.is_default && !model.hidden)
        .map(|model| model.model.clone());
    let models = model_list
        .data
        .into_iter()
        .filter(|model| !model.hidden)
        .map(|model| {
            let efforts = model
                .supported_reasoning_efforts
                .into_iter()
                .filter_map(|effort| known_effort(&effort.reasoning_effort))
                .map(str::to_string)
                .collect::<Vec<_>>();
            let default_effort = known_effort(&model.default_reasoning_effort)
                .map(str::to_string)
                .filter(|effort| efforts.contains(effort));
            ModelOption {
                id: model.model,
                label: model.display_name,
                default_effort,
                efforts,
            }
        })
        .collect::<Vec<_>>();
    let default_model = resolved.model.or(catalog_default_model);
    let default_effort = resolved
        .reasoning_effort
        .map(|effort| effort.as_str().to_string())
        .or_else(|| {
            default_model.as_ref().and_then(|default_model| {
                models
                    .iter()
                    .find(|model| &model.id == default_model)
                    .and_then(|model| model.default_effort.clone())
            })
        });
    Ok(ModelOptionsResponse {
        default_model,
        default_effort,
        models,
    })
}

fn known_effort(value: &str) -> Option<&'static str> {
    ReasoningEffort::value_variants()
        .iter()
        .find(|effort| effort.as_str() == value)
        .map(ReasoningEffort::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::watch_web::claude_defaults::AppliedSettings;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use rstest::rstest;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use tower::ServiceExt;

    #[derive(Default)]
    struct FakeModelOptionsSource {
        engines: Mutex<Vec<Engine>>,
    }

    impl ModelOptionsSource for FakeModelOptionsSource {
        fn load(&self, engine: Engine) -> anyhow::Result<ModelOptionsResponse> {
            self.engines.lock().unwrap().push(engine);
            Ok(ModelOptionsResponse {
                default_model: Some("fixture-model-default".to_string()),
                default_effort: Some("medium".to_string()),
                models: vec![ModelOption {
                    id: "fixture-model-default".to_string(),
                    label: "Fixture model".to_string(),
                    default_effort: Some("medium".to_string()),
                    efforts: vec!["low".to_string(), "medium".to_string()],
                }],
            })
        }
    }

    async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
        let response = router
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn returns_the_engine_model_options() {
        let source = Arc::new(FakeModelOptionsSource::default());
        let router = router_with_source(source.clone());

        let (status, body) = get(&router, "/model-options?engine=codex").await;

        assert_eq!(
            (status, body, source.engines.lock().unwrap().clone()),
            (
                StatusCode::OK,
                json!({
                    "defaultModel": "fixture-model-default",
                    "defaultEffort": "medium",
                    "models": [{
                        "id": "fixture-model-default",
                        "label": "Fixture model",
                        "defaultEffort": "medium",
                        "efforts": ["low", "medium"],
                    }],
                }),
                vec![Engine::Codex],
            ),
        );
    }

    #[test]
    fn maps_codex_model_catalog_defaults_and_supported_efforts() {
        let response = json!({
            "data": [
                {
                    "model": "fixture-model-one",
                    "displayName": "Fixture One",
                    "hidden": false,
                    "isDefault": true,
                    "defaultReasoningEffort": "high",
                    "supportedReasoningEfforts": [
                        { "reasoningEffort": "low", "description": "Low" },
                        { "reasoningEffort": "high", "description": "High" },
                        { "reasoningEffort": "persistent", "description": "Persistent" },
                        { "reasoningEffort": "focused", "description": "Provider specific" }
                    ]
                },
                {
                    "model": "fixture-model-two",
                    "displayName": "Fixture Two",
                    "hidden": false,
                    "isDefault": false,
                    "defaultReasoningEffort": "low",
                    "supportedReasoningEfforts": [
                        { "reasoningEffort": "low", "description": "Low" }
                    ]
                },
                {
                    "model": "fixture-hidden-model",
                    "displayName": "Hidden fixture",
                    "hidden": true,
                    "isDefault": false,
                    "defaultReasoningEffort": "medium",
                    "supportedReasoningEfforts": []
                }
            ],
            "nextCursor": null
        });
        let catalog = codex_options(
            response,
            ResolvedLaunchOptions {
                engine: Engine::Codex,
                model: None,
                reasoning_effort: None,
            },
        )
        .unwrap();

        assert_eq!(
            catalog,
            ModelOptionsResponse {
                default_model: Some("fixture-model-one".to_string()),
                default_effort: Some("high".to_string()),
                models: vec![
                    ModelOption {
                        id: "fixture-model-one".to_string(),
                        label: "Fixture One".to_string(),
                        default_effort: Some("high".to_string()),
                        efforts: ["low", "high", "persistent"].map(str::to_string).to_vec(),
                    },
                    ModelOption {
                        id: "fixture-model-two".to_string(),
                        label: "Fixture Two".to_string(),
                        default_effort: Some("low".to_string()),
                        efforts: vec!["low".to_string()],
                    },
                ],
            },
        );
    }

    fn applied(model: &str, effort: &str) -> AppliedSettings {
        AppliedSettings {
            model: model.to_string(),
            effort: Some(effort.to_string()),
        }
    }

    #[rstest]
    #[case::default_is_an_alias(
        ClaudeDefaults {
            default: Some(applied("fixture-sonnet-id", "xhigh")),
            by_alias: HashMap::from([
                ("opus", applied("fixture-opus-id", "high")),
                ("sonnet", applied("fixture-sonnet-id", "low")),
                ("haiku", applied("fixture-haiku-id", "focused")),
            ]),
        },
        Some("sonnet"),
        Some("xhigh"),
        [Some("high"), Some("low"), None, None]
    )]
    #[case::default_is_not_an_alias(
        ClaudeDefaults {
            default: Some(applied("fixture-pinned-id", "focused")),
            by_alias: HashMap::from([("fable", applied("fixture-fable-id", "max"))]),
        },
        Some("fixture-pinned-id"),
        None,
        [None, None, None, Some("max")]
    )]
    #[case::nothing_could_be_asked(ClaudeDefaults::default(), None, None, [None; 4])]
    fn builds_claude_options_from_the_applied_settings(
        #[case] defaults: ClaudeDefaults,
        #[case] default_model: Option<&str>,
        #[case] default_effort: Option<&str>,
        #[case] model_efforts: [Option<&str>; 4],
    ) {
        let models = [
            ("opus", "Opus"),
            ("sonnet", "Sonnet"),
            ("haiku", "Haiku"),
            ("fable", "Fable"),
        ]
        .into_iter()
        .zip(model_efforts)
        .map(|((id, label), effort)| ModelOption {
            id: id.to_string(),
            label: label.to_string(),
            default_effort: effort.map(str::to_string),
            efforts: ["low", "medium", "high", "xhigh", "max"]
                .map(str::to_string)
                .to_vec(),
        })
        .collect();

        assert_eq!(
            claude_options(defaults),
            ModelOptionsResponse {
                default_model: default_model.map(str::to_string),
                default_effort: default_effort.map(str::to_string),
                models,
            },
        );
    }
}
