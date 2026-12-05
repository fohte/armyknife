use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use super::store;
use crate::commands::agent::types::{ChildLaunchPermission, Session, SessionStatus};
use crate::shared::config::AgentConfig;
use crate::shared::sanitize::strip_angle_brackets;

pub(super) fn load_routing_context(
    sessions_dir: &Path,
    session_id: &str,
    load_config: impl FnOnce() -> Result<AgentConfig>,
) -> (Option<Session>, AgentConfig) {
    let session = match store::load_session_from(sessions_dir, session_id) {
        Ok(session) => session,
        Err(error) => {
            tracing::warn!(
                event = "agent.delegated_request_notification.session_lookup_failed",
                session = %session_id,
                error = %format!("{error:#}"),
            );
            None
        }
    };
    let agent_config = load_agent_config_for_session(session.as_ref(), load_config);
    (session, agent_config)
}

fn load_agent_config_for_session(
    session: Option<&Session>,
    load_config: impl FnOnce() -> Result<AgentConfig>,
) -> AgentConfig {
    let Some(session) = session else {
        return AgentConfig::default();
    };
    if session.child_launch != ChildLaunchPermission::Deny
        || session.ancestor_session_ids.is_empty()
    {
        return AgentConfig::default();
    }
    match load_config() {
        Ok(agent_config) => agent_config,
        Err(error) => {
            tracing::warn!(
                event = "agent.delegated_request_notification.config_load_failed",
                session = %session.session_id,
                error = %format!("{error:#}"),
            );
            AgentConfig::default()
        }
    }
}

pub(super) fn notify_if_delegated_request(
    sessions_dir: &Path,
    session: Option<&Session>,
    request_type: &str,
    request: &impl Serialize,
    agent_config: &AgentConfig,
    mut notify: impl FnMut(&str, &str) -> Result<()>,
) -> Result<bool> {
    let Some(template) = agent_config.delegated_request_notification.as_deref() else {
        return Ok(false);
    };
    let Some(session) = session else {
        return Ok(false);
    };
    if session.child_launch != ChildLaunchPermission::Deny {
        return Ok(false);
    }
    let Some(parent_session_id) = session.ancestor_session_ids.last() else {
        return Ok(false);
    };
    let Some(parent) = store::load_session_from(sessions_dir, parent_session_id)? else {
        return Ok(false);
    };
    if parent.status == SessionStatus::Ended {
        return Ok(false);
    }

    let request = serde_json::to_string_pretty(&serde_json::json!({
        "type": request_type,
        "request": request,
    }))?;
    // Keep the JSON value intact while preventing it from closing the template's envelope.
    let request = request.replace('<', "\\u003c").replace('>', "\\u003e");
    let message = template
        .replace("{session_id}", &strip_angle_brackets(&session.session_id))
        .replace("{request}", &strip_angle_brackets(&request));
    // A confirmed send is needed to decide whether to record a local fallback.
    match notify(parent_session_id, &message) {
        Ok(()) => Ok(true),
        Err(error) => {
            tracing::warn!(
                event = "agent.delegated_request_notification.delivery_failed",
                session = %session.session_id,
                parent_session = %parent_session_id,
                error = %format!("{error:#}"),
            );
            Ok(false)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RequestOutcome<T> {
    Recorded(T),
    Forwarded,
}

pub(super) fn notify_or_record<T>(
    sessions_dir: &Path,
    session: Option<&Session>,
    request_type: &str,
    request: &impl Serialize,
    agent_config: &AgentConfig,
    notify: impl FnMut(&str, &str) -> Result<()>,
    record: impl FnOnce() -> Result<T>,
) -> Result<RequestOutcome<T>> {
    if notify_if_delegated_request(
        sessions_dir,
        session,
        request_type,
        request,
        agent_config,
        notify,
    )? {
        return Ok(RequestOutcome::Forwarded);
    }
    Ok(RequestOutcome::Recorded(record()?))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rstest::{fixture, rstest};
    use serde_json::json;
    use tempfile::TempDir;

    use super::{load_routing_context, notify_if_delegated_request};
    use crate::commands::agent::store;
    use crate::shared::config::AgentConfig;

    #[fixture]
    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("temporary sessions directory should be created")
    }

    fn save_session(sessions_dir: &Path, session_id: &str, status: &str, ancestors: &[&str]) {
        let session = serde_json::from_value(json!({
            "session_id": session_id,
            "cwd": "/tmp/fixture-worktree",
            "status": status,
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "child_launch": if ancestors.is_empty() { "allow" } else { "deny" },
            "ancestor_session_ids": ancestors,
        }))
        .expect("test session should deserialize");
        store::save_session_to(sessions_dir, &session).expect("test session should save");
    }

    fn config(template: Option<&str>) -> AgentConfig {
        AgentConfig {
            delegated_request_notification: template.map(str::to_string),
            ..AgentConfig::default()
        }
    }

    #[rstest]
    fn does_not_load_config_for_a_non_delegated_session(sessions_dir: TempDir) {
        save_session(sessions_dir.path(), "session-a", "running", &[]);
        let mut config_loaded = false;

        let (session, agent_config) =
            load_routing_context(sessions_dir.path(), "session-a", || {
                config_loaded = true;
                anyhow::bail!("invalid config")
            });

        assert_eq!(
            (
                session.map(|session| session.session_id),
                agent_config,
                config_loaded,
            ),
            (Some("session-a".to_string()), AgentConfig::default(), false),
        );
    }

    #[rstest]
    fn uses_default_config_when_loading_a_delegated_session_config_fails(sessions_dir: TempDir) {
        save_session(
            sessions_dir.path(),
            "child-session",
            "running",
            &["parent-session"],
        );

        let mut config_loaded = false;
        let (session, agent_config) =
            load_routing_context(sessions_dir.path(), "child-session", || {
                config_loaded = true;
                anyhow::bail!("invalid config")
            });

        assert_eq!(
            (
                session.map(|session| session.session_id),
                agent_config,
                config_loaded,
            ),
            (
                Some("child-session".to_string()),
                AgentConfig::default(),
                true,
            ),
        );
    }

    #[rstest]
    fn loads_config_for_a_delegated_session(sessions_dir: TempDir) {
        save_session(
            sessions_dir.path(),
            "child-session",
            "running",
            &["parent-session"],
        );
        let expected = config(Some("{session_id}: {request}"));
        let mut config_loaded = false;

        let (session, agent_config) =
            load_routing_context(sessions_dir.path(), "child-session", || {
                config_loaded = true;
                Ok(config(Some("{session_id}: {request}")))
            });

        assert_eq!(
            (
                session.map(|session| session.session_id),
                agent_config,
                config_loaded,
            ),
            (Some("child-session".to_string()), expected, true,),
        );
    }

    #[rstest]
    fn sends_the_typed_request_to_the_live_parent(sessions_dir: TempDir) {
        save_session(sessions_dir.path(), "parent-session", "paused", &[]);
        save_session(
            sessions_dir.path(),
            "child-session",
            "running",
            &["parent-session"],
        );
        let child = store::load_session_from(sessions_dir.path(), "child-session")
            .expect("child session should load");
        let mut sent = None;

        let notified = notify_if_delegated_request(
            sessions_dir.path(),
            child.as_ref(),
            "proposal",
            &json!({
                "title": "Pick a format",
                "options": [{
                    "label": "Compact",
                    "description": "A <small> format",
                    "pros": ["Fast"],
                    "cons": [],
                    "recommended": true,
                }],
            }),
            &config(Some("Delegate {session_id}: {request}")),
            |recipient, message| {
                sent = Some((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("request should be delivered");

        assert_eq!(
            (notified, sent),
            (
                true,
                Some((
                    "parent-session".to_string(),
                    "Delegate child-session: {\n  \"request\": {\n    \"options\": [\n      {\n        \"cons\": [],\n        \"description\": \"A \\u003csmall\\u003e format\",\n        \"label\": \"Compact\",\n        \"pros\": [\n          \"Fast\"\n        ],\n        \"recommended\": true\n      }\n    ],\n    \"title\": \"Pick a format\"\n  },\n  \"type\": \"proposal\"\n}".to_string(),
                )),
            ),
        );
    }

    #[rstest]
    #[case::template_unset(None, "running", &[], "running", false)]
    #[case::not_delegated(Some("{request}"), "running", &[], "running", false)]
    #[case::parent_missing(Some("{request}"), "running", &["missing-parent"], "running", false)]
    #[case::parent_ended(Some("{request}"), "ended", &["parent-session"], "running", false)]
    #[case::parent_paused(Some("{request}"), "paused", &["parent-session"], "running", true)]
    fn routes_only_when_configured_and_parent_is_available(
        sessions_dir: TempDir,
        #[case] template: Option<&str>,
        #[case] parent_status: &str,
        #[case] ancestors: &[&str],
        #[case] child_status: &str,
        #[case] expected: bool,
    ) {
        if ancestors.first() == Some(&"parent-session") {
            save_session(sessions_dir.path(), "parent-session", parent_status, &[]);
        }
        save_session(
            sessions_dir.path(),
            "child-session",
            child_status,
            ancestors,
        );
        let child = store::load_session_from(sessions_dir.path(), "child-session")
            .expect("child session should load");
        let mut messages = Vec::new();

        let actual = notify_if_delegated_request(
            sessions_dir.path(),
            child.as_ref(),
            "todo",
            &json!({"title": "Check the layout"}),
            &config(template),
            |recipient, message| {
                messages.push((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("request routing should succeed");

        assert_eq!(
            (actual, messages),
            (
                expected,
                if expected {
                    vec![(
                        "parent-session".to_string(),
                        "{\n  \"request\": {\n    \"title\": \"Check the layout\"\n  },\n  \"type\": \"todo\"\n}".to_string(),
                    )]
                } else {
                    vec![]
                },
            ),
        );
    }

    #[rstest]
    fn records_the_request_when_delivery_fails(sessions_dir: TempDir) {
        save_session(sessions_dir.path(), "parent-session", "running", &[]);
        save_session(
            sessions_dir.path(),
            "child-session",
            "running",
            &["parent-session"],
        );
        let child = store::load_session_from(sessions_dir.path(), "child-session")
            .expect("child session should load");

        let actual = super::notify_or_record(
            sessions_dir.path(),
            child.as_ref(),
            "todo",
            &json!({"title": "Check the layout"}),
            &config(Some("{request}")),
            |_, _| anyhow::bail!("parent ended during delivery"),
            || Ok("saved locally"),
        )
        .expect("request should be recorded after delivery fails");

        assert_eq!(actual, super::RequestOutcome::Recorded("saved locally"));
    }
}
