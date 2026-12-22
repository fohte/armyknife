use std::path::Path;

use anyhow::Result;

use crate::commands::agent::store;
use crate::commands::agent::types::Session;

/// Claude Code resolves each of these aliases to the latest model of the family.
const FAMILIES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// Adds `--model` to the Claude resume arguments while a latest-model update is
/// pending, and marks it resumed so that the next finished turn completes it.
pub(super) fn add_latest_model_arg(
    sessions_dir: &Path,
    session: &Session,
    args: &mut Vec<String>,
) -> Result<()> {
    let Some(alias) = session.model.as_deref().and_then(family_alias) else {
        return Ok(());
    };
    if store::mark_latest_model_update_resumed(sessions_dir, &session.session_id)? {
        args.extend(["--model".to_string(), alias]);
    }
    Ok(())
}

fn family_alias(model: &str) -> Option<String> {
    // Whole segments only, so that `opusplan` is not taken for `opus`.
    let family = model
        .split(|character: char| !character.is_ascii_alphanumeric())
        .find_map(|segment| FAMILIES.into_iter().find(|family| *family == segment))?;
    let context = if model.ends_with("[1m]") { "[1m]" } else { "" };
    Some(format!("{family}{context}"))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    #[rstest]
    #[case::opus("claude-opus-1-2", Some("opus"))]
    #[case::sonnet_with_1m_context("claude-sonnet-1-2[1m]", Some("sonnet[1m]"))]
    #[case::dated_haiku("claude-haiku-1-2-20000101", Some("haiku"))]
    #[case::version_before_the_family("claude-1-2-fable-20000101", Some("fable"))]
    #[case::other_family("claude-fixture-1", None)]
    #[case::family_inside_a_word("opusplan", None)]
    fn family_alias_keeps_the_family_and_context_window(
        #[case] model: &str,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(family_alias(model).as_deref(), expected);
    }

    #[rstest]
    #[case::requested(
        true,
        Some("claude-opus-1-2"),
        &["--resume", "fixture-session", "--model", "opus"]
    )]
    #[case::not_requested(false, Some("claude-opus-1-2"), &["--resume", "fixture-session"])]
    #[case::unknown_family(true, Some("claude-fixture-1"), &["--resume", "fixture-session"])]
    #[case::unknown_model(true, None, &["--resume", "fixture-session"])]
    fn every_resume_passes_the_alias_while_an_update_is_asked_for(
        #[case] requested: bool,
        #[case] model: Option<&str>,
        #[case] expected: &[&str],
    ) {
        let temp_dir = tempfile::tempdir().unwrap();
        let session: Session = serde_json::from_value(json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/worktree",
            "status": "paused",
            "created_at": "2000-01-01T00:00:00Z",
            "updated_at": "2000-01-01T00:00:00Z",
            "model": model,
        }))
        .unwrap();
        store::save_session_to(temp_dir.path(), &session).unwrap();
        if requested {
            store::request_latest_model_update(temp_dir.path(), "fixture-session").unwrap();
        }

        // The second one stands for a resume after a pause with no response in between.
        let resumes = [(); 2].map(|()| {
            let mut args = vec!["--resume".to_string(), "fixture-session".to_string()];
            add_latest_model_arg(temp_dir.path(), &session, &mut args).unwrap();
            args
        });

        assert_eq!(resumes, [expected, expected]);
    }
}
