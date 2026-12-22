use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::commands::agent::types::ReasoningEffort;

use super::{AgentConfig, AgentProfileTypeConfig, AgentProfileTypeEngine};

/// Temporary replacement for one type of the selected profile, ignored after `expires_at`.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema-gen", schemars(extend("additionalProperties" = false)))]
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct AgentProfileTypeOverride {
    /// Coding agent CLI used instead of the profile type's engine.
    pub engine: AgentProfileTypeEngine,

    /// Model used instead of the profile type's model; never merged with the original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema-gen", schemars(length(min = 1)))]
    pub model: Option<String>,

    /// Reasoning effort used instead of the profile type's; never merged with the original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,

    /// RFC 3339 UTC time after which this override is ignored.
    #[cfg_attr(feature = "schema-gen", schemars(with = "String"))]
    pub expires_at: DateTime<Utc>,
}

impl AgentProfileTypeOverride {
    pub fn is_active_at(&self, now: DateTime<Utc>) -> bool {
        self.expires_at > now
    }

    fn settings(&self) -> AgentProfileTypeConfig {
        AgentProfileTypeConfig {
            engine: self.engine,
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort,
        }
    }
}

impl AgentConfig {
    /// Replace the selected profile's types with their unexpired overrides.
    ///
    /// Overrides that are expired or have no matching type are dropped, so the
    /// remaining `profile_overrides` are exactly the ones in effect.
    pub(super) fn apply_profile_overrides(&mut self, now: DateTime<Utc>) {
        let profile = self
            .active_profile
            .as_deref()
            .and_then(|name| self.profiles.get_mut(name));
        let Some(profile) = profile else {
            self.profile_overrides.clear();
            return;
        };
        self.profile_overrides
            .retain(|type_name, profile_override| {
                let applies = profile_override.is_active_at(now) && profile.contains_key(type_name);
                if applies {
                    profile.insert(type_name.clone(), profile_override.settings());
                }
                applies
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rstest::{fixture, rstest};

    fn at(time: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(time)
            .expect("test time should be valid")
            .with_timezone(&Utc)
    }

    #[fixture]
    fn agent_config() -> AgentConfig {
        serde_yaml::from_str(indoc! {"
            active_profile: sample-profile
            profiles:
              sample-profile:
                delegate:
                  engine: codex
                  model: model-ember
                  reasoning_effort: high
                review:
                  engine: claude
                  model: model-raven
            profile_overrides:
              delegate:
                engine: claude
                model: model-slate
                expires_at: 2030-01-01T00:00:00Z
              missing-type:
                engine: claude
                expires_at: 2030-01-01T00:00:00Z
        "})
        .expect("agent config should parse")
    }

    #[rstest]
    #[case::active("2029-12-31T23:59:59Z", Some(("claude", Some("model-slate"), None)))]
    #[case::at_expiry("2030-01-01T00:00:00Z", Some(("codex", Some("model-ember"), Some("high"))))]
    #[case::expired("2030-01-01T00:00:01Z", Some(("codex", Some("model-ember"), Some("high"))))]
    fn apply_replaces_type_only_while_active(
        mut agent_config: AgentConfig,
        #[case] now: &str,
        #[case] expected: Option<(&str, Option<&str>, Option<&str>)>,
    ) {
        agent_config.apply_profile_overrides(at(now));

        let delegate = &agent_config.profiles["sample-profile"]["delegate"];
        assert_eq!(
            Some((
                delegate.engine.as_str(),
                delegate.model.as_deref(),
                delegate.reasoning_effort.map(|effort| effort.as_str()),
            )),
            expected,
        );
    }

    #[rstest]
    fn apply_keeps_only_overrides_in_effect(mut agent_config: AgentConfig) {
        agent_config.apply_profile_overrides(at("2029-12-31T23:59:59Z"));

        let mut applied = agent_config.profile_overrides.keys().collect::<Vec<_>>();
        applied.sort();
        assert_eq!(applied, ["delegate"]);
    }

    #[rstest]
    fn apply_drops_overrides_without_selected_profile(mut agent_config: AgentConfig) {
        agent_config.active_profile = None;

        agent_config.apply_profile_overrides(at("2029-12-31T23:59:59Z"));

        assert_eq!(agent_config.profile_overrides.len(), 0);
    }
}
