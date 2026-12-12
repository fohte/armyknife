use anyhow::{Context, Result, anyhow, ensure};
use chrono::{DateTime, SubsecRound, TimeDelta, Utc};
use clap::{ArgGroup, Args, ValueEnum};
use serde_yaml::Value;

use super::mapping_child;
use crate::commands::agent::auto_pause::parse_duration;
use crate::commands::agent::types::ReasoningEffort;
use crate::commands::agent::usage::model::EngineQuota;
use crate::shared::config::{AgentProfileTypeEngine, AgentProfileTypeOverride};

/// Engines whose quota reset time can end an override.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum UntilResetEngine {
    Codex,
}

/// Temporarily replace one type of the selected profile, or remove that replacement.
#[derive(Args, Clone, PartialEq, Eq)]
#[command(group(ArgGroup::new("expiry").args(["until", "until_reset", "clear"]).required(true)))]
pub struct OverrideProfileArgs {
    /// Type of the selected profile to override
    #[arg(value_name = "TYPE")]
    pub type_name: String,

    /// Engine replacing the type's engine
    #[arg(long, value_enum, required_unless_present = "clear")]
    pub engine: Option<AgentProfileTypeEngine>,

    /// Model replacing the type's model
    #[arg(
        long,
        conflicts_with = "clear",
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
    )]
    pub model: Option<String>,

    /// Reasoning effort replacing the type's reasoning effort
    #[arg(long, value_enum, conflicts_with = "clear")]
    pub reasoning_effort: Option<ReasoningEffort>,

    /// RFC 3339 time or duration (e.g. `1d8h`) after which the original settings return
    #[arg(long)]
    pub until: Option<String>,

    /// Keep the override until the engine's quota resets, read once now
    #[arg(long, value_enum)]
    pub until_reset: Option<UntilResetEngine>,

    /// Remove the override of this type
    #[arg(long, conflicts_with_all = ["engine", "model", "reasoning_effort"])]
    pub clear: bool,
}

impl OverrideProfileArgs {
    pub(super) fn build_override(
        &self,
        now: DateTime<Utc>,
        read_codex_quota: impl FnOnce() -> Result<Option<EngineQuota>>,
    ) -> Result<AgentProfileTypeOverride> {
        let expires_at = match (&self.until, self.until_reset) {
            (Some(until), _) => parse_until(until, now)?,
            (None, Some(UntilResetEngine::Codex)) => {
                codex_reset_deadline(read_codex_quota()?, now)?
            }
            (None, None) => return Err(anyhow!("--until or --until-reset is required")),
        };
        Ok(AgentProfileTypeOverride {
            engine: self.engine.context("--engine is required")?,
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort,
            expires_at,
        })
    }
}

fn parse_until(input: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let deadline = match DateTime::parse_from_rfc3339(input) {
        Ok(time) => time.with_timezone(&Utc),
        Err(_) => {
            let duration = parse_duration(input).map_err(|error| {
                anyhow!("--until must be an RFC 3339 time or a duration like `1d8h`: {error}")
            })?;
            TimeDelta::from_std(duration)
                .ok()
                .and_then(|delta| now.checked_add_signed(delta))
                .with_context(|| format!("--until `{input}` is out of range"))?
        }
    };
    ensure_future(deadline, now)
}

/// Use the most-used window because it limits when Codex is usable again. Windows that already
/// reset are skipped, but the chosen window must report its reset time: falling back to another
/// window's time could bring a still-exhausted Codex back too early.
fn codex_reset_deadline(quota: Option<EngineQuota>, now: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let quota = quota.context("Codex quota is unavailable")?;
    let window = [quota.rate_limits.five_hour, quota.rate_limits.seven_day]
        .into_iter()
        .flatten()
        .filter(|window| window.resets_at.is_none_or(|time| time > now.timestamp()))
        .max_by(|left, right| left.used_percentage.total_cmp(&right.used_percentage))
        .context("Codex quota has no window that resets in the future")?;
    let resets_at = window
        .resets_at
        .context("Codex quota window has no reset time")?;
    DateTime::from_timestamp(resets_at, 0).context("Codex quota reset time is out of range")
}

fn ensure_future(deadline: DateTime<Utc>, now: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let deadline = deadline.trunc_subsecs(0);
    ensure!(
        deadline > now,
        "expiry {} is not in the future",
        deadline.to_rfc3339()
    );
    Ok(deadline)
}

pub(super) fn set_override(
    document: &mut Value,
    type_name: &str,
    profile_override: &AgentProfileTypeOverride,
    now: DateTime<Utc>,
) -> Result<()> {
    let overrides = pruned_overrides_mapping(document, now)?;
    overrides.insert(
        Value::String(type_name.to_string()),
        serde_yaml::to_value(profile_override).context("failed to serialize profile override")?,
    );
    Ok(())
}

pub(super) fn clear_override(
    document: &mut Value,
    type_name: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    pruned_overrides_mapping(document, now)?.remove(type_name);
    Ok(())
}

/// Drop expired entries on every write so they do not accumulate. Entries that fail to
/// parse are kept because they may hold settings the user still wants to repair.
fn pruned_overrides_mapping(
    document: &mut Value,
    now: DateTime<Utc>,
) -> Result<&mut serde_yaml::Mapping> {
    let agent = mapping_child(document, "agent")?;
    let overrides = mapping_child(agent, "profile_overrides")?
        .as_mapping_mut()
        .context("agent.profile_overrides must be a YAML mapping")?;
    overrides.retain(|_, value| {
        serde_yaml::from_value::<AgentProfileTypeOverride>(value.clone())
            .map(|profile_override| profile_override.is_active_at(now))
            .unwrap_or(true)
    });
    Ok(overrides)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::model::{RateLimitWindow, RateLimits};
    use rstest::rstest;

    fn at(time: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(time)
            .expect("test time should be valid")
            .with_timezone(&Utc)
    }

    #[rstest]
    #[case::rfc3339_utc("2026-12-13T00:00:00Z", Some("2026-12-13T00:00:00+00:00"))]
    #[case::rfc3339_offset("2026-12-13T09:00:00+09:00", Some("2026-12-13T00:00:00+00:00"))]
    #[case::duration("1d8h", Some("2026-12-13T20:00:00+00:00"))]
    #[case::past_time("2026-12-11T00:00:00Z", None)]
    #[case::current_time("2026-12-12T12:00:00Z", None)]
    #[case::bare_number("30", None)]
    #[case::garbage("tomorrow", None)]
    fn parse_until_resolves_future_deadlines(#[case] input: &str, #[case] expected: Option<&str>) {
        let now = at("2026-12-12T12:00:00Z");

        assert_eq!(
            parse_until(input, now).ok().map(|time| time.to_rfc3339()),
            expected.map(str::to_string),
        );
    }

    fn quota(
        five_hour: Option<(f64, Option<i64>)>,
        seven_day: Option<(f64, Option<i64>)>,
    ) -> EngineQuota {
        let window = |(used_percentage, resets_at)| RateLimitWindow {
            used_percentage,
            resets_at,
            window_seconds: 0,
        };
        EngineQuota {
            engine: Engine::Codex,
            rate_limits: RateLimits {
                five_hour: five_hour.map(window),
                seven_day: seven_day.map(window),
            },
            observed_at: at("2026-12-12T11:00:00Z"),
        }
    }

    // 2026-12-12T13:00:00Z and 2026-12-14T00:00:00Z
    const SOON: i64 = 1_797_080_400;
    const LATER: i64 = 1_797_206_400;

    #[rstest]
    #[case::highest_usage_is_seven_day(
        Some(quota(Some((40.0, Some(SOON))), Some((90.0, Some(LATER))))),
        Some("2026-12-14T00:00:00+00:00")
    )]
    #[case::highest_usage_is_five_hour(
        Some(quota(Some((95.0, Some(SOON))), Some((10.0, Some(LATER))))),
        Some("2026-12-12T13:00:00+00:00")
    )]
    #[case::single_window(
        Some(quota(None, Some((10.0, Some(LATER))))),
        Some("2026-12-14T00:00:00+00:00")
    )]
    #[case::unreadable(None, None)]
    #[case::no_windows(Some(quota(None, None)), None)]
    #[case::most_used_window_without_reset_time(
        Some(quota(Some((95.0, None)), Some((10.0, Some(LATER))))),
        None
    )]
    #[case::less_used_window_without_reset_time(
        Some(quota(Some((95.0, Some(SOON))), Some((10.0, None)))),
        Some("2026-12-12T13:00:00+00:00")
    )]
    #[case::skips_most_used_window_already_reset(
        Some(quota(Some((95.0, Some(1_000))), Some((10.0, Some(LATER))))),
        Some("2026-12-14T00:00:00+00:00")
    )]
    #[case::all_windows_already_reset(Some(quota(Some((95.0, Some(1_000))), None)), None)]
    fn codex_reset_deadline_uses_highest_usage_window(
        #[case] quota: Option<EngineQuota>,
        #[case] expected: Option<&str>,
    ) {
        let now = at("2026-12-12T12:00:00Z");

        assert_eq!(
            codex_reset_deadline(quota, now)
                .ok()
                .map(|time| time.to_rfc3339()),
            expected.map(str::to_string),
        );
    }
}
