use anyhow::{Context, Result};

use crate::shared::config::{Config, ResolvedAgentProfileType, load_config};

use super::{CommonNewArgs, NewArgs};

pub(super) fn dispatch(
    args: &NewArgs,
    dry_run: impl FnOnce(&CommonNewArgs) -> Result<()>,
    regular: impl FnOnce(&NewArgs) -> Result<()>,
) -> Result<()> {
    if args.dry_run {
        dry_run(&args.common)
    } else {
        regular(args)
    }
}

pub(super) fn run_dry_run(common: &CommonNewArgs) -> Result<()> {
    print!("{}", dry_run_output(common, &load_config()?)?);
    Ok(())
}

fn dry_run_output(common: &CommonNewArgs, config: &Config) -> Result<String> {
    let type_name = common
        .type_name
        .as_deref()
        .context("--dry-run requires --type")?;
    let resolved = config.agent.resolve_profile_type(type_name)?;
    let launch_options =
        super::launch_options::resolve_profile_type_launch_options(common, &resolved)?;
    Ok(format_dry_run(common, &resolved, &launch_options))
}

pub(super) fn format_dry_run(
    common: &CommonNewArgs,
    resolved: &ResolvedAgentProfileType,
    launch_options: &super::launch_options::ResolvedProfileTypeLaunchOptions,
) -> String {
    let source = if resolved.override_expires_at.is_some() {
        format!("agent.profile_overrides[{:?}]", resolved.type_name)
    } else {
        format!(
            "agent.profiles[{:?}][{:?}]",
            resolved.profile_name, resolved.type_name
        )
    };
    let engine_source = source_of(common.engine.map(|_| "--engine"), &source, "engine");
    let model_source = source_of(common.model.as_deref().map(|_| "--model"), &source, "model");
    let reasoning_effort_source = source_of(
        common.reasoning_effort.map(|_| "--reasoning-effort"),
        &source,
        "reasoning_effort",
    );
    format!(
        "Resolved agent launch settings:\n  profile: {}\n  type: {}\n  engine: {}\n    source: {engine_source}\n  model: {}\n    source: {model_source}\n  reasoning effort: {}\n    source: {reasoning_effort_source}\n",
        resolved.profile_name,
        resolved.type_name,
        launch_options.engine.process_name(),
        launch_options.model,
        launch_options.reasoning_effort.as_str(),
    )
}

fn source_of(flag: Option<&str>, profile_source: &str, field: &str) -> String {
    flag.map(str::to_string)
        .unwrap_or_else(|| format!("{profile_source}.{field}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::new::launch_options::ResolvedProfileTypeLaunchOptions;
    use crate::commands::agent::types::{Engine, ReasoningEffort};
    use crate::shared::config::{AgentProfileTypeConfig, AgentProfileTypeEngine};
    use clap::Parser;
    use indoc::indoc;
    use rstest::rstest;

    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        common: CommonNewArgs,
    }

    #[rstest]
    fn dry_run_rejects_persistent_effort_for_claude() {
        let config: Config = serde_yaml::from_str(indoc! {"
            agent:
              active_profile: sample-profile
              profiles:
                sample-profile:
                  review-type:
                    engine: claude
                    model: model-slate
                    reasoning_effort: persistent
        "})
        .expect("test config should parse");
        let common = TestCli::try_parse_from(["a", "--type", "review-type"])
            .expect("common args should parse")
            .common;

        assert_eq!(
            dry_run_output(&common, &config).map_err(|error| error.to_string()),
            Err("reasoning effort `persistent` is not supported by engine `claude`".to_string()),
        );
    }

    #[rstest]
    #[case::profile(
        None,
        indoc! {"
            Resolved agent launch settings:
              profile: sample-profile
              type: review-type
              engine: claude
                source: agent.profiles[\"sample-profile\"][\"review-type\"].engine
              model: model-slate
                source: agent.profiles[\"sample-profile\"][\"review-type\"].model
              reasoning effort: low
                source: agent.profiles[\"sample-profile\"][\"review-type\"].reasoning_effort
        "}
    )]
    #[case::override_settings(
        Some("2100-01-01T00:00:00Z"),
        indoc! {"
            Resolved agent launch settings:
              profile: sample-profile
              type: review-type
              engine: claude
                source: agent.profile_overrides[\"review-type\"].engine
              model: model-slate
                source: agent.profile_overrides[\"review-type\"].model
              reasoning effort: low
                source: agent.profile_overrides[\"review-type\"].reasoning_effort
        "}
    )]
    fn dry_run_source_names_the_override_when_one_applies(
        #[case] override_expires_at: Option<&str>,
        #[case] expected: &str,
    ) {
        let common = TestCli::try_parse_from(["a"])
            .expect("common args should parse")
            .common;
        let resolved = ResolvedAgentProfileType {
            profile_name: "sample-profile".to_string(),
            type_name: "review-type".to_string(),
            settings: AgentProfileTypeConfig {
                engine: AgentProfileTypeEngine::Claude,
                model: Some("model-slate".to_string()),
                reasoning_effort: Some(ReasoningEffort::Low),
            },
            override_expires_at: override_expires_at.map(|time| {
                chrono::DateTime::parse_from_rfc3339(time)
                    .expect("test time should be valid")
                    .with_timezone(&chrono::Utc)
            }),
        };
        let launch_options = ResolvedProfileTypeLaunchOptions {
            engine: Engine::Claude,
            model: "model-slate".to_string(),
            reasoning_effort: ReasoningEffort::Low,
        };

        assert_eq!(
            format_dry_run(&common, &resolved, &launch_options),
            expected
        );
    }
}
