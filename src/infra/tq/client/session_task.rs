//! Creating a task for an agent session and linking the two.

use std::process::Command;

use serde::Deserialize;

use super::{Result, TASK_CREATE_ARGS, TqClient, run_prepared_tq_command, run_tq_command};
use crate::infra::external_tool::ExternalTool;
use crate::infra::tq::TqSessionProvider;

/// The part of a newly created task that linking and the caller need.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TqCreatedTask {
    pub id: String,
    pub number: u32,
}

impl TqClient {
    /// Creates a task in the user's name.
    pub fn create_task(&self, title: &str, label: Option<&str>) -> Result<TqCreatedTask> {
        let output = run_tq_command(&build_create_task_args(title, label))?;
        Ok(serde_json::from_slice(&output.stdout)?)
    }

    pub fn link_session(
        &self,
        provider: TqSessionProvider,
        session_id: &str,
        task_id: &str,
    ) -> Result<()> {
        let args = build_link_args(task_id);
        let mut command = ExternalTool::Tq.command();
        command.args(&args);
        set_session_env(&mut command, provider, session_id);
        run_prepared_tq_command(command, &args)?;
        Ok(())
    }
}

fn build_create_task_args(title: &str, label: Option<&str>) -> Vec<String> {
    let mut args = TASK_CREATE_ARGS
        .iter()
        .map(|arg| arg.to_string())
        .collect::<Vec<_>>();
    if let Some(label) = label {
        args.extend(["--labels".to_owned(), label.to_owned()]);
    }
    // A title may start with a dash.
    args.extend(["--".to_owned(), title.to_owned()]);
    args
}

fn build_link_args(task_id: &str) -> Vec<String> {
    vec!["link".to_owned(), "--".to_owned(), task_id.to_owned()]
}

/// The CLI picks the session from the environment, and this process may itself run under an
/// agent, so the other provider's variable has to go.
fn set_session_env(command: &mut Command, provider: TqSessionProvider, session_id: &str) {
    let (set, unset) = match provider {
        TqSessionProvider::Codex => ("CODEX_SESSION_ID", "TQ_SESSION_ID"),
        TqSessionProvider::ClaudeCode | TqSessionProvider::Unknown => {
            ("TQ_SESSION_ID", "CODEX_SESSION_ID")
        }
    };
    command.env(set, session_id).env_remove(unset);
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::with_label(
        Some("dev/sample-repo"),
        &["task", "create", "--labels", "dev/sample-repo", "--", "-sample title"],
    )]
    #[case::without_label(None, &["task", "create", "--", "-sample title"])]
    fn builds_a_task_create_command(#[case] label: Option<&str>, #[case] expected: &[&str]) {
        assert_eq!(build_create_task_args("-sample title", label), expected);
    }

    #[rstest]
    fn a_task_id_starting_with_a_dash_is_not_an_option() {
        assert_eq!(
            build_link_args("-sample-task-id"),
            ["link", "--", "-sample-task-id"],
        );
    }

    #[rstest]
    #[case::claude(TqSessionProvider::ClaudeCode, "TQ_SESSION_ID", "CODEX_SESSION_ID")]
    #[case::codex(TqSessionProvider::Codex, "CODEX_SESSION_ID", "TQ_SESSION_ID")]
    fn link_names_the_session_only_through_its_providers_variable(
        #[case] provider: TqSessionProvider,
        #[case] set: &str,
        #[case] unset: &str,
    ) {
        let mut command = Command::new("sample-command");
        set_session_env(&mut command, provider, "sample-session");

        let mut actual = command.get_envs().collect::<Vec<_>>();
        actual.sort();
        let mut expected = vec![
            (OsStr::new(set), Some(OsStr::new("sample-session"))),
            (OsStr::new(unset), None),
        ];
        expected.sort();
        assert_eq!(actual, expected);
    }
}
