use std::collections::HashSet;
use std::io;

use anyhow::Result;

use super::Session;
use super::children::{living_descendants, plan_children_to_close};

pub(super) fn plan_watch_web_children_to_close(
    session: &Session,
    close_children: Option<bool>,
    load_sessions: impl FnOnce() -> Result<Vec<Session>>,
) -> Result<Vec<Session>> {
    match close_children {
        None => {
            let all_sessions = load_sessions()?;
            plan_children_to_close(session, &all_sessions, None, &mut io::sink())
        }
        Some(false) => Ok(Vec::new()),
        Some(true) => {
            let all_sessions = load_sessions()?;
            Ok(living_descendants(session, &all_sessions, &HashSet::new()))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::commands::agent::close::test_support::session;

    #[test]
    fn close_requires_a_choice_when_living_children_exist() {
        let mut parent = session();
        parent.session_id = "parent-session".to_string();
        let mut child = session();
        child.session_id = "child-session".to_string();
        child.ancestor_session_ids = vec![parent.session_id.clone()];
        let load_calls = Cell::new(0);

        let result = plan_watch_web_children_to_close(&parent, None, || {
            load_calls.set(load_calls.get() + 1);
            Ok(vec![parent.clone(), child])
        })
        .map(|descendants| {
            descendants
                .into_iter()
                .map(|descendant| descendant.session_id)
                .collect::<Vec<_>>()
        })
        .map_err(|error| error.to_string());

        assert_eq!(
            (
                result,
                load_calls.get(),
            ),
            (
                Err("Choose whether to close these sessions with `--children close` or leave them running with `--children keep`".to_string()),
                1,
            ),
        );
    }
}
