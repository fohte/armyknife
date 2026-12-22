use std::collections::HashSet;
use std::future::Future;
use std::io::{self, Write};

use anyhow::Result;

use super::{CloseChildrenChoice, Session};

fn living_direct_children(session: &Session, sessions: &[Session]) -> Vec<Session> {
    sessions
        .iter()
        .filter(|candidate| {
            candidate.is_living() && candidate.is_direct_child_of(&session.session_id)
        })
        .cloned()
        .collect()
}

pub(super) fn plan_children_to_close(
    session: &Session,
    sessions: &[Session],
    choice: Option<CloseChildrenChoice>,
    writer: &mut impl Write,
) -> Result<Vec<Session>> {
    let children = living_direct_children(session, sessions);
    if select_children_to_close(session, &children, choice, writer)?.is_empty() {
        return Ok(Vec::new());
    }
    Ok(living_descendants(session, sessions, &HashSet::new()))
}

pub(super) fn plan_worktree_children_to_close(
    target_sessions: &[Session],
    sessions: &[Session],
    choice: Option<CloseChildrenChoice>,
    writer: &mut impl Write,
) -> Result<Vec<Session>> {
    let target_session_ids = target_sessions
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<HashSet<_>>();
    let parents_with_external_children = target_sessions
        .iter()
        .filter_map(|parent| {
            let children = living_direct_children(parent, sessions)
                .into_iter()
                .filter(|child| !target_session_ids.contains(&child.session_id))
                .collect::<Vec<_>>();
            (!children.is_empty()).then_some((parent, children))
        })
        .collect::<Vec<_>>();

    for (parent, children) in &parents_with_external_children {
        write_living_children(parent, children, writer)?;
    }
    if parents_with_external_children.is_empty() {
        return Ok(Vec::new());
    }
    match choice {
        None => Err(super::CloseChildrenChoiceRequired.into()),
        Some(CloseChildrenChoice::Keep) => Ok(Vec::new()),
        Some(CloseChildrenChoice::Close) => {
            let mut descendants_by_id = std::collections::HashMap::new();
            for (_, children) in parents_with_external_children {
                for child in children {
                    descendants_by_id
                        .entry(child.session_id.clone())
                        .or_insert_with(|| child.clone());
                    for descendant in living_descendants(&child, sessions, &HashSet::new()) {
                        descendants_by_id
                            .entry(descendant.session_id.clone())
                            .or_insert(descendant);
                    }
                }
            }
            let mut descendants = descendants_by_id.into_values().collect::<Vec<_>>();
            descendants.sort_by(|left, right| {
                right
                    .ancestor_session_ids
                    .len()
                    .cmp(&left.ancestor_session_ids.len())
                    .then_with(|| left.session_id.cmp(&right.session_id))
            });
            Ok(descendants)
        }
    }
}

pub(super) fn living_descendants(
    session: &Session,
    sessions: &[Session],
    already_closed: &HashSet<String>,
) -> Vec<Session> {
    let mut descendants = sessions
        .iter()
        .filter(|candidate| {
            candidate.session_id != session.session_id
                && candidate.is_living()
                && candidate
                    .ancestor_session_ids
                    .iter()
                    .any(|ancestor_id| ancestor_id == &session.session_id)
                && !already_closed.contains(&candidate.session_id)
        })
        .cloned()
        .collect::<Vec<_>>();
    descendants.sort_by(|left, right| {
        right
            .ancestor_session_ids
            .len()
            .cmp(&left.ancestor_session_ids.len())
            .then_with(|| left.session_id.cmp(&right.session_id))
    });
    descendants
}

pub(super) fn validate_close_sessions(
    sessions: &[Session],
    force: bool,
    stop_and_close: bool,
) -> Result<()> {
    for session in sessions {
        super::validate_close_session(session, force, stop_and_close)?;
    }
    Ok(())
}

pub(super) async fn close_descendants<L, V, F, Fut>(
    parent: &Session,
    initial_descendants: Vec<Session>,
    closed_sessions: &mut Vec<String>,
    mut load_sessions: L,
    mut validate: V,
    mut close_session: F,
) -> Result<()>
where
    L: FnMut() -> Result<Vec<Session>>,
    V: FnMut(&[Session]) -> Result<()>,
    F: FnMut(Session) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let mut closed_ids = closed_sessions.iter().cloned().collect::<HashSet<_>>();
    let mut descendants = initial_descendants;

    loop {
        validate(&descendants)?;
        execute_close_plan(descendants, closed_sessions, &mut close_session).await?;
        closed_ids.extend(closed_sessions.iter().cloned());

        let latest_sessions = load_sessions()?;
        descendants = living_descendants(parent, &latest_sessions, &closed_ids);
        if descendants.is_empty() {
            return Ok(());
        }
    }
}

pub(super) async fn execute_close_plan<F, Fut>(
    sessions: Vec<Session>,
    closed_sessions: &mut Vec<String>,
    close_session: F,
) -> Result<()>
where
    F: FnMut(Session) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    execute_close_plan_with_state(sessions, closed_sessions, close_session, |session_id| {
        Ok(super::super::store::load_session(session_id)?
            .is_none_or(|session| !session.is_living()))
    })
    .await
}

async fn execute_close_plan_with_state<F, Fut, S>(
    sessions: Vec<Session>,
    closed_sessions: &mut Vec<String>,
    mut close_session: F,
    mut is_closed: S,
) -> Result<()>
where
    F: FnMut(Session) -> Fut,
    Fut: Future<Output = Result<()>>,
    S: FnMut(&str) -> Result<bool>,
{
    for session in sessions {
        let session_id = session.session_id.clone();
        if let Err(error) = close_session(session).await {
            return match is_closed(&session_id) {
                Ok(true) => {
                    closed_sessions.push(session_id.clone());
                    Err(error.context(format!(
                        "Child session `{session_id}` was no longer living when close failed"
                    )))
                }
                Ok(false) => Err(error.context(format!(
                    "Failed to close child session `{session_id}`"
                ))),
                Err(state_error) => Err(error.context(format!(
                    "Failed to close child session `{session_id}`; could not inspect its final state: {state_error}"
                ))),
            };
        }
        closed_sessions.push(session_id);
    }
    Ok(())
}

pub(super) fn include_closed_children_context<T>(
    result: Result<T>,
    closed_children: &[String],
) -> Result<T> {
    match result {
        Err(error) if !closed_children.is_empty() => Err(error.context(format!(
            "Child sessions no longer living before failure: {}",
            closed_children.join(", ")
        ))),
        result => result,
    }
}

fn select_children_to_close(
    session: &Session,
    children: &[Session],
    choice: Option<CloseChildrenChoice>,
    writer: &mut impl Write,
) -> Result<Vec<Session>> {
    if children.is_empty() {
        return Ok(Vec::new());
    }
    write_living_children(session, children, writer)?;
    match choice {
        None => Err(super::CloseChildrenChoiceRequired.into()),
        Some(CloseChildrenChoice::Close) => Ok(children.to_vec()),
        Some(CloseChildrenChoice::Keep) => Ok(Vec::new()),
    }
}

fn write_living_children(
    session: &Session,
    children: &[Session],
    writer: &mut impl Write,
) -> io::Result<()> {
    writeln!(
        writer,
        "Session `{}` has living direct children:",
        session.session_id
    )?;
    for child in children {
        writeln!(
            writer,
            "  - {} ({}){}",
            child.session_id,
            child.status.display_name(),
            child
                .label
                .as_deref()
                .map(|label| format!(": {label}"))
                .unwrap_or_default()
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use chrono::Utc;
    use indoc::indoc;
    use rstest::{fixture, rstest};

    use super::*;
    use crate::commands::agent::close::test_support::session;
    use crate::commands::agent::types::SessionStatus;

    fn descendant(session_id: &str, ancestors: &[&str]) -> Session {
        let mut session = session();
        session.session_id = session_id.to_string();
        session.ancestor_session_ids = ancestors.iter().map(|id| (*id).to_string()).collect();
        session
    }

    #[fixture]
    fn child_close_tree(mut session: Session) -> (Session, Vec<Session>) {
        session.session_id = "root-session".to_string();
        let mut ended_child = descendant("ended-child", &["root-session"]);
        ended_child.status = SessionStatus::Ended;
        let mut archived_child = descendant("archived-child", &["root-session"]);
        archived_child.archived_at = Some(Utc::now());
        let sessions = vec![
            session.clone(),
            descendant("child-a", &["root-session"]),
            descendant("grandchild-a", &["root-session", "child-a"]),
            descendant(
                "great-grandchild-a",
                &["root-session", "child-a", "grandchild-a"],
            ),
            descendant("child-b", &["root-session"]),
            ended_child,
            archived_child,
            descendant("unrelated-child", &["other-session"]),
        ];
        (session, sessions)
    }

    #[rstest]
    #[case::closes_children(
        vec!["child-session"],
        Some(CloseChildrenChoice::Close),
        Ok(vec!["child-session"]),
    )]
    #[case::keeps_children(
        vec!["child-session"],
        Some(CloseChildrenChoice::Keep),
        Ok(vec![]),
    )]
    #[case::does_not_require_a_choice_without_children(vec![], None, Ok(vec![]))]
    #[case::requires_a_choice_with_children(
        vec!["child-session"],
        None,
        Err("Choose whether to close these sessions with `--children close` or leave them running with `--children keep`".to_string()),
    )]
    fn selects_living_children_for_close(
        #[case] child_ids: Vec<&str>,
        #[case] choice: Option<CloseChildrenChoice>,
        #[case] expected: std::result::Result<Vec<&str>, String>,
    ) {
        let mut parent = session();
        parent.session_id = "root-session".to_string();
        let children = child_ids
            .into_iter()
            .map(|session_id| descendant(session_id, &["root-session"]))
            .collect::<Vec<_>>();
        let mut output = Vec::new();
        let actual = select_children_to_close(&parent, &children, choice, &mut output)
            .map(|selected| {
                selected
                    .into_iter()
                    .map(|child| child.session_id)
                    .collect::<Vec<_>>()
            })
            .map_err(|error| error.to_string());

        assert_eq!(
            (
                actual,
                String::from_utf8(output).expect("the output is valid UTF-8"),
            ),
            (
                expected.map(|ids| ids.into_iter().map(str::to_string).collect()),
                if children.is_empty() {
                    String::new()
                } else {
                    "Session `root-session` has living direct children:\n  - child-session (stopped)\n"
                        .to_string()
                },
            ),
        );
    }

    #[rstest]
    #[case::close_recursively(
        Some(CloseChildrenChoice::Close),
        Ok(vec!["great-grandchild-a", "grandchild-a", "child-a", "child-b"]),
        "Session `root-session` has living direct children:\n  - child-a (stopped)\n  - child-b (stopped)\n",
    )]
    #[case::keep_children(
        Some(CloseChildrenChoice::Keep),
        Ok(vec![]),
        "Session `root-session` has living direct children:\n  - child-a (stopped)\n  - child-b (stopped)\n",
    )]
    #[case::requires_a_choice(
        None,
        Err(
            "Choose whether to close these sessions with `--children close` or leave them running with `--children keep`"
        ),
        "Session `root-session` has living direct children:\n  - child-a (stopped)\n  - child-b (stopped)\n"
    )]
    #[tokio::test]
    async fn plans_living_descendants_and_closes_them_deepest_first(
        child_close_tree: (Session, Vec<Session>),
        #[case] choice: Option<CloseChildrenChoice>,
        #[case] expected_plan: std::result::Result<Vec<&str>, &str>,
        #[case] expected_output: &str,
    ) {
        let (parent, sessions) = child_close_tree;
        let mut output = Vec::new();
        let planned = plan_children_to_close(&parent, &sessions, choice, &mut output);
        let calls = RefCell::new(Vec::new());
        let mut closed_sessions = Vec::new();
        let actual_plan = match planned {
            Ok(plan) => {
                let planned_ids = plan
                    .iter()
                    .map(|session| session.session_id.clone())
                    .collect::<Vec<_>>();
                execute_close_plan_with_state(
                    plan,
                    &mut closed_sessions,
                    |session| {
                        let calls = &calls;
                        async move {
                            calls.borrow_mut().push(session.session_id);
                            Ok(())
                        }
                    },
                    |_| Ok(false),
                )
                .await
                .expect("planned child sessions should close");
                Ok(planned_ids)
            }
            Err(error) => Err(error.to_string()),
        };
        let expected_plan = expected_plan
            .map(|ids| ids.into_iter().map(str::to_string).collect())
            .map_err(str::to_string);
        let expected_closed: Vec<String> = expected_plan.clone().unwrap_or_default();

        assert_eq!(
            (
                actual_plan,
                closed_sessions,
                calls.into_inner(),
                String::from_utf8(output).expect("the output is valid UTF-8"),
            ),
            (
                expected_plan,
                expected_closed.clone(),
                expected_closed,
                expected_output.to_string(),
            ),
        );
    }

    #[rstest]
    #[case::requires_a_choice(
        None,
        true,
        Err(
            "Choose whether to close these sessions with `--children close` or leave them running with `--children keep`"
        ),
        indoc! {"
            Session `worktree-parent` has living direct children:
              - external-child (stopped)
        "}
    )]
    #[case::keeps_external_children(
        Some(CloseChildrenChoice::Keep),
        true,
        Ok(vec![]),
        indoc! {"
            Session `worktree-parent` has living direct children:
              - external-child (stopped)
        "},
    )]
    #[case::closes_external_descendants(
        Some(CloseChildrenChoice::Close),
        true,
        Ok(vec!["external-grandchild", "external-child"]),
        indoc! {"
            Session `worktree-parent` has living direct children:
              - external-child (stopped)
        "},
    )]
    #[case::does_not_require_a_choice_without_external_children(
        None,
        false,
        Ok(vec![]),
        "",
    )]
    fn plans_children_of_worktree_sessions(
        #[case] choice: Option<CloseChildrenChoice>,
        #[case] has_external_children: bool,
        #[case] expected: std::result::Result<Vec<&str>, &str>,
        #[case] expected_output: &str,
        mut session: Session,
    ) {
        session.session_id = "worktree-parent".to_string();
        let worktree_child = descendant("worktree-child", &["worktree-parent"]);
        let mut sessions = vec![session.clone(), worktree_child.clone()];
        if has_external_children {
            sessions.push(descendant("external-child", &["worktree-parent"]));
            sessions.push(descendant(
                "external-grandchild",
                &["worktree-parent", "external-child"],
            ));
            let mut ended_child = descendant("ended-child", &["worktree-parent"]);
            ended_child.status = SessionStatus::Ended;
            sessions.push(ended_child);
            let mut archived_child = descendant("archived-child", &["worktree-parent"]);
            archived_child.archived_at = Some(Utc::now());
            sessions.push(archived_child);
        }
        let target_sessions = vec![session, worktree_child];
        let mut output = Vec::new();

        let actual =
            plan_worktree_children_to_close(&target_sessions, &sessions, choice, &mut output)
                .map(|planned| {
                    planned
                        .into_iter()
                        .map(|child| child.session_id)
                        .collect::<Vec<_>>()
                })
                .map_err(|error| error.to_string());
        let expected = expected
            .map(|ids| ids.into_iter().map(str::to_string).collect::<Vec<_>>())
            .map_err(str::to_string);

        assert_eq!(
            (
                actual,
                String::from_utf8(output).expect("the output is valid UTF-8"),
            ),
            (expected, expected_output.to_string()),
        );
    }

    #[rstest]
    fn includes_target_descendants_once_when_closing_an_external_child(mut session: Session) {
        session.session_id = "worktree-parent".to_string();
        let target_descendant = descendant(
            "worktree-descendant",
            &["worktree-parent", "external-child"],
        );
        let external_child = descendant("external-child", &["worktree-parent"]);
        let external_grandchild = descendant(
            "external-grandchild",
            &["worktree-parent", "external-child", "worktree-descendant"],
        );
        let target_sessions = vec![session.clone(), target_descendant.clone()];
        let sessions = vec![
            session,
            target_descendant,
            external_child,
            external_grandchild,
        ];
        let mut output = Vec::new();

        let actual = plan_worktree_children_to_close(
            &target_sessions,
            &sessions,
            Some(CloseChildrenChoice::Close),
            &mut output,
        )
        .map(|planned| {
            planned
                .into_iter()
                .map(|child| child.session_id)
                .collect::<Vec<_>>()
        })
        .map_err(|error| error.to_string());

        assert_eq!(
            (
                actual,
                String::from_utf8(output).expect("the output is valid UTF-8"),
            ),
            (
                Ok(vec![
                    "external-grandchild".to_string(),
                    "worktree-descendant".to_string(),
                    "external-child".to_string(),
                ]),
                indoc! {"
                    Session `worktree-parent` has living direct children:
                      - external-child (stopped)
                    Session `worktree-descendant` has living direct children:
                      - external-grandchild (stopped)
                "}
                .to_string(),
            ),
        );
    }

    #[rstest]
    fn does_not_require_a_choice_when_no_living_children_exist(mut session: Session) {
        session.session_id = "root-session".to_string();
        let mut ended_child = descendant("ended-child", &["root-session"]);
        ended_child.status = SessionStatus::Ended;
        let mut archived_child = descendant("archived-child", &["root-session"]);
        archived_child.archived_at = Some(Utc::now());
        let sessions = vec![session.clone(), ended_child, archived_child];
        let mut output = Vec::new();
        let actual = plan_children_to_close(&session, &sessions, None, &mut output)
            .map(|children| children.len())
            .map_err(|error| error.to_string());

        assert_eq!((actual, output), (Ok(0), Vec::<u8>::new()));
    }

    #[tokio::test]
    async fn closes_descendants_registered_after_the_initial_snapshot() {
        let mut parent = session();
        parent.session_id = "root-session".to_string();
        let first_child = descendant("child-a", &["root-session"]);
        let registered_child = descendant("child-b", &["root-session"]);
        let mut first_update = vec![
            parent.clone(),
            first_child.clone(),
            registered_child.clone(),
        ];
        first_update[1].status = SessionStatus::Ended;
        let mut final_update = first_update.clone();
        final_update[2].status = SessionStatus::Ended;
        let snapshots = RefCell::new(VecDeque::from([first_update, final_update]));
        let validation_counts = RefCell::new(Vec::new());
        let calls = RefCell::new(Vec::new());
        let mut closed_sessions = Vec::new();

        let result = close_descendants(
            &parent,
            vec![first_child],
            &mut closed_sessions,
            || Ok(snapshots.borrow_mut().pop_front().unwrap_or_default()),
            |sessions| {
                validation_counts.borrow_mut().push(sessions.len());
                Ok(())
            },
            |child| {
                let calls = &calls;
                async move {
                    calls.borrow_mut().push(child.session_id);
                    Ok(())
                }
            },
        )
        .await
        .map_err(|error| error.to_string());

        assert_eq!(
            (
                result,
                closed_sessions,
                calls.into_inner(),
                validation_counts.into_inner(),
                snapshots.into_inner().len(),
            ),
            (
                Ok(()),
                vec!["child-a".to_string(), "child-b".to_string()],
                vec!["child-a".to_string(), "child-b".to_string()],
                vec![1, 1],
                0,
            ),
        );
    }

    #[tokio::test]
    async fn records_a_child_that_ended_before_worktree_cleanup_failed() {
        let first_child = descendant("child-a", &["root-session"]);
        let second_child = descendant("child-b", &["root-session"]);
        let calls = RefCell::new(Vec::new());
        let mut closed_sessions = Vec::new();
        let result = execute_close_plan_with_state(
            vec![first_child, second_child],
            &mut closed_sessions,
            |session| {
                let calls = &calls;
                async move {
                    let session_id = session.session_id;
                    calls.borrow_mut().push(session_id.clone());
                    if session_id == "child-b" {
                        anyhow::bail!("worktree cleanup failed")
                    }
                    Ok(())
                }
            },
            |session_id| Ok(session_id == "child-b"),
        )
        .await
        .map_err(|error| format!("{error:#}"));

        assert_eq!(
            (result, closed_sessions, calls.into_inner()),
            (
                Err("Child session `child-b` was no longer living when close failed: worktree cleanup failed".to_string()),
                vec!["child-a".to_string(), "child-b".to_string()],
                vec!["child-a".to_string(), "child-b".to_string()],
            ),
        );
    }
}
