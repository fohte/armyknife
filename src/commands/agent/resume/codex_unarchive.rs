use anyhow::Result;

/// `codex resume` stops at an unarchive confirmation for an archived thread. A failed unarchive
/// still launches it so that Codex handles the thread itself.
pub(super) fn launch_after_unarchive(
    session_id: &str,
    unarchive: impl FnOnce(&str) -> Result<()>,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if let Err(error) = unarchive(session_id) {
        tracing::warn!(
            event = "agent.resume.codex_unarchive_failed",
            session = %session_id,
            error = %format!("{error:#}"),
        );
    }
    launch()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use rstest::rstest;

    use super::launch_after_unarchive;

    #[rstest]
    #[case::unarchived(None)]
    #[case::unarchive_failed(Some("app-server is unavailable"))]
    fn launches_codex_after_trying_to_unarchive(#[case] failure: Option<&str>) {
        let calls = RefCell::new(Vec::new());

        let result = launch_after_unarchive(
            "resume-target",
            |session_id| {
                calls.borrow_mut().push(format!("unarchive {session_id}"));
                failure.map_or(Ok(()), |message| Err(anyhow::anyhow!("{message}")))
            },
            || {
                calls.borrow_mut().push("launch".to_string());
                Ok(())
            },
        );

        assert_eq!(
            (result.is_ok(), calls.into_inner()),
            (
                true,
                vec!["unarchive resume-target".to_string(), "launch".to_string()],
            ),
        );
    }
}
