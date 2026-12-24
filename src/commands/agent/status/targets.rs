//! Turns what `--until` and `--until-approved` name into targets to wait on.

use anyhow::{Result, anyhow, bail};
use chrono::{DateTime, Utc};
use lazy_regex::{regex, regex_captures};

use super::super::types::{AgentWait, ObservedTarget, WaitTarget};
use super::super::wait::{Lookup, Progress, StateSource, is_over};
use crate::infra::github::{IssueOrPrKind, PrNumberQuery};

enum Requested {
    GitHub {
        query: PrNumberQuery,
        approval: bool,
    },
    TqTask(u64),
}

fn parse_until(value: &str) -> Result<Requested> {
    if let Some((_, number)) = regex_captures!(r"^tq-([0-9]+)$", value)
        && let Ok(number) = number.parse()
    {
        return Ok(Requested::TqTask(number));
    }
    parse_github(value)
        .map(|(query, _)| Requested::GitHub {
            query,
            approval: false,
        })
        .ok_or_else(|| {
            anyhow!(
                "`{value}` is not a target --until accepts; use `owner/repo#123`, a GitHub pull \
                 request or issue URL, or `tq-123`"
            )
        })
}

fn parse_until_approved(value: &str) -> Result<Requested> {
    match parse_github(value) {
        Some((query, false)) => Ok(Requested::GitHub {
            query,
            approval: true,
        }),
        _ => bail!(
            "`{value}` is not a pull request; --until-approved accepts `owner/repo#123` or \
             `https://github.com/owner/repo/pull/123` (use --until for an issue or a tq task)"
        ),
    }
}

/// The issue or pull request `value` names, and whether it names it as an issue.
fn parse_github(value: &str) -> Option<(PrNumberQuery, bool)> {
    let (owner, repo, number, as_issue) = if let Some((_, owner, repo, kind, number)) = regex_captures!(
        r"^https://github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)/(pull|issues)/([0-9]+)$",
        value
    ) {
        (owner, repo, number, kind == "issues")
    } else {
        let (_, owner, repo, number) =
            regex_captures!(r"^([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)#([0-9]+)$", value)?;
        (owner, repo, number, false)
    };
    let query = PrNumberQuery {
        owner: owner.to_string(),
        repo: repo.to_string(),
        number: number.parse().ok()?,
    };
    Some((query, as_issue))
}

/// How to register what `note` mentions, so that the session is resumed for it.
pub(super) fn targets_suggestion(kind: &str, note: &str) -> Option<String> {
    let mut references: Vec<&str> = Vec::new();
    for found in regex!(
        r"https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/(?:pull|issues)/[0-9]+|\b[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+#[0-9]+|\btq-[0-9]+\b"
    )
    .find_iter(note)
    {
        if !references.contains(&found.as_str()) {
            references.push(found.as_str());
        }
    }
    if references.is_empty() {
        return None;
    }
    let flags = references
        .iter()
        .map(|reference| format!("--until {reference}"))
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!(
        "If you have work left once these settle, register them so that this session is resumed \
         by itself (use --until-approved <PR> to resume on approval):\n  a agent status set {} {} \
         {flags}",
        shell_quote(kind),
        shell_quote(note),
    ))
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The wait to save and what the agent should be told about it, or why waiting
/// would be wrong.
pub(super) async fn resolve(
    until: &[String],
    until_approved: &[String],
    created_pr_urls: &[String],
    source: &impl StateSource,
) -> Result<(AgentWait, Option<String>)> {
    let requested = until
        .iter()
        .map(|value| parse_until(value).map(|requested| (value, requested)))
        .chain(
            until_approved
                .iter()
                .map(|value| parse_until_approved(value).map(|requested| (value, requested))),
        )
        .collect::<Result<Vec<_>>>()?;

    let mut queries = Vec::new();
    let mut tasks = Vec::new();
    for (_, requested) in &requested {
        match requested {
            Requested::GitHub { query, .. } => queries.push(query.clone()),
            Requested::TqTask(number) => tasks.push(*number),
        }
    }
    let lookup = Lookup::fetch(source, &queries, &tasks).await;

    let targets = requested
        .into_iter()
        .map(|(value, requested)| target_of(value, requested, &lookup))
        .collect::<Result<Vec<_>>>()?;
    let progress = reject_unwaitable(&targets, &lookup)?;
    let notice = standing_changes_notice(&targets, &lookup, created_pr_urls);
    let observed = targets
        .iter()
        .zip(progress)
        .map(|(target, progress)| lookup.observe(target, progress, &ObservedTarget::default()))
        .collect();
    let wait = AgentWait {
        targets,
        observed,
        notified: false,
    };
    Ok((wait, notice))
}

/// Changes requested before the wait do not end it, so the agent may have
/// overlooked them.
fn standing_changes_notice(
    targets: &[WaitTarget],
    lookup: &Lookup,
    created_pr_urls: &[String],
) -> Option<String> {
    let since_ever = Some(DateTime::<Utc>::MIN_UTC);
    let requested = targets
        .iter()
        .filter(|target| {
            lookup.progress(target, since_ever, created_pr_urls) == Progress::ChangesRequested
        })
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    (!requested.is_empty()).then(|| {
        format!(
            "Changes are already requested on {}. This wait does not end for changes requested \
             before it was registered, so if they are not addressed yet, address them now instead \
             of waiting.",
            requested.join(", "),
        )
    })
}

fn target_of(value: &str, requested: Requested, lookup: &Lookup) -> Result<WaitTarget> {
    let unreachable = |how: &str| {
        anyhow!(
            "could not get the state of `{value}`, so nothing was saved; check that {how} works \
             and run the command again"
        )
    };
    let missing = || {
        anyhow!(
            "`{value}` does not exist, so nothing was saved; check the reference and run the \
             command again"
        )
    };

    match requested {
        Requested::TqTask(number) => match lookup.tasks.get(&number) {
            None => Err(unreachable(&format!("`tq task get {number}`"))),
            Some(None) => Err(missing()),
            Some(Some(_)) => Ok(WaitTarget::TqTask { number }),
        },
        Requested::GitHub { query, approval } => {
            let item = match lookup.github.get(&query) {
                None => return Err(unreachable("`gh auth status`")),
                Some(None) => return Err(missing()),
                Some(Some(item)) => item,
            };
            let PrNumberQuery {
                owner,
                repo,
                number,
            } = query;
            match (item.kind, approval) {
                (IssueOrPrKind::PullRequest, false) => Ok(WaitTarget::PullRequest {
                    owner,
                    repo,
                    number,
                }),
                (IssueOrPrKind::PullRequest, true) => Ok(WaitTarget::PullRequestApproval {
                    owner,
                    repo,
                    number,
                }),
                (IssueOrPrKind::Issue, false) => Ok(WaitTarget::Issue {
                    owner,
                    repo,
                    number,
                }),
                (IssueOrPrKind::Issue, true) => bail!(
                    "`{value}` is an issue, which cannot be approved; use `--until {value}` to \
                     wait until it is closed"
                ),
            }
        }
    }
}

/// Fails when a target can no longer settle, or when all have settled already.
fn reject_unwaitable(targets: &[WaitTarget], lookup: &Lookup) -> Result<Vec<Progress>> {
    let progress = targets
        .iter()
        .map(|target| lookup.progress(target, None, &[]))
        .collect::<Vec<_>>();
    if let Some((target, progress)) = targets
        .iter()
        .zip(&progress)
        .find(|(_, progress)| progress.needs_decision())
    {
        bail!(
            "`{target}` was {}, so it will not settle; decide how to proceed instead of waiting \
             for it",
            progress.label(),
        );
    }
    if is_over(&progress) {
        let results = targets
            .iter()
            .zip(&progress)
            .map(|(target, progress)| format!("{target} is {}", progress.label()))
            .collect::<Vec<_>>()
            .join(", ");
        bail!("nothing to wait for: {results}; continue your work instead of waiting");
    }
    Ok(progress)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use rstest::rstest;

    use super::super::super::wait::testing::{
        FakeSource, approved_pull_request, issue, merge_target, observed, pull_request, query,
        tq_task,
    };
    use super::*;
    use crate::infra::github::IssueOrPrState;

    /// `#1` is an open pull request, `#2` an open issue, `#3` a merged and `#4`
    /// an abandoned pull request, `#5` is missing and `#6` an approved pull
    /// request. tq task 1 is open, 2 completed and 3 missing.
    fn source() -> FakeSource {
        FakeSource(Lookup {
            github: HashMap::from([
                (query(1), pull_request(IssueOrPrState::Open)),
                (query(2), issue(IssueOrPrState::Open)),
                (query(3), pull_request(IssueOrPrState::Merged)),
                (query(4), pull_request(IssueOrPrState::Closed)),
                (query(5), None),
                (query(6), approved_pull_request()),
            ]),
            tasks: HashMap::from([
                (1, tq_task(1, "todo")),
                (2, tq_task(2, "completed")),
                (3, None),
            ]),
        })
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    async fn resolved(until: &[&str], until_approved: &[&str]) -> Result<Vec<WaitTarget>, String> {
        resolve(&strings(until), &strings(until_approved), &[], &source())
            .await
            .map(|(wait, _)| wait.targets)
            .map_err(|error| error.to_string())
    }

    #[tokio::test]
    async fn reads_every_form_of_target() {
        let actual = resolved(
            &[
                "example-org/sample#1",
                "https://github.com/example-org/sample/pull/1",
                "https://github.com/example-org/sample/issues/2",
                "tq-1",
                "example-org/sample#3",
            ],
            &["https://github.com/example-org/sample/pull/1"],
        )
        .await;

        assert_eq!(
            actual,
            Ok(vec![
                merge_target(1),
                merge_target(1),
                WaitTarget::Issue {
                    owner: "example-org".to_string(),
                    repo: "sample".to_string(),
                    number: 2,
                },
                WaitTarget::TqTask { number: 1 },
                merge_target(3),
                WaitTarget::PullRequestApproval {
                    owner: "example-org".to_string(),
                    repo: "sample".to_string(),
                    number: 1,
                },
            ]),
        );
    }

    #[tokio::test]
    async fn keeps_what_the_lookup_learned_of_each_target() {
        let targets = strings(&["example-org/sample#3", "tq-1"]);

        let actual = resolve(&targets, &[], &[], &source())
            .await
            .map(|(wait, _)| wait.observed)
            .map_err(|error| error.to_string());

        assert_eq!(
            actual,
            Ok(vec![
                observed(Progress::Merged),
                ObservedTarget {
                    progress: Progress::Pending,
                    title: Some("Sample task".to_string()),
                    task_id: Some("sample-task-1".to_string()),
                },
            ]),
        );
    }

    #[rstest]
    #[case::unreadable(
        &["#1"],
        &[],
        "`#1` is not a target --until accepts; use `owner/repo#123`, a GitHub pull request or issue URL, or `tq-123`"
    )]
    #[case::approval_of_a_task(
        &[],
        &["tq-1"],
        "`tq-1` is not a pull request; --until-approved accepts `owner/repo#123` or `https://github.com/owner/repo/pull/123` (use --until for an issue or a tq task)"
    )]
    #[case::approval_of_an_issue_url(
        &[],
        &["https://github.com/example-org/sample/issues/2"],
        "`https://github.com/example-org/sample/issues/2` is not a pull request; --until-approved accepts `owner/repo#123` or `https://github.com/owner/repo/pull/123` (use --until for an issue or a tq task)"
    )]
    #[case::approval_of_an_issue_number(
        &[],
        &["example-org/sample#2"],
        "`example-org/sample#2` is an issue, which cannot be approved; use `--until example-org/sample#2` to wait until it is closed"
    )]
    #[case::missing_number(
        &["example-org/sample#5"],
        &[],
        "`example-org/sample#5` does not exist, so nothing was saved; check the reference and run the command again"
    )]
    #[case::missing_task(
        &["tq-3"],
        &[],
        "`tq-3` does not exist, so nothing was saved; check the reference and run the command again"
    )]
    #[case::unfetched_number(
        &["example-org/sample#9"],
        &[],
        "could not get the state of `example-org/sample#9`, so nothing was saved; check that `gh auth status` works and run the command again"
    )]
    #[case::unfetched_task(
        &["tq-9"],
        &[],
        "could not get the state of `tq-9`, so nothing was saved; check that `tq task get 9` works and run the command again"
    )]
    #[case::abandoned(
        &["example-org/sample#1", "example-org/sample#4"],
        &[],
        "`example-org/sample#4` was closed without merging, so it will not settle; decide how to proceed instead of waiting for it"
    )]
    #[case::all_settled(
        &["example-org/sample#3", "tq-2"],
        &["example-org/sample#6"],
        "nothing to wait for: example-org/sample#3 is merged, tq-2 is completed, example-org/sample#6 is approved; continue your work instead of waiting"
    )]
    #[tokio::test]
    async fn refuses_targets_it_should_not_wait_on(
        #[case] until: &[&str],
        #[case] until_approved: &[&str],
        #[case] expected: &str,
    ) {
        assert_eq!(
            resolved(until, until_approved).await,
            Err(expected.to_string()),
        );
    }
}
