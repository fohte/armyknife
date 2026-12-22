use anyhow::Result;
use clap::Args;

use crate::commands::agent::peer::notify;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ParentNotificationArgs {
    #[arg(long)]
    pub session_id: String,
    #[arg(long)]
    pub recipient_session_id: String,
    #[arg(long, allow_hyphen_values = true)]
    pub message: String,
}

#[cfg(not(test))]
pub(super) fn spawn(session_id: &str, recipient_session_id: &str, message: &str) {
    crate::infra::process::spawn_self_detached(
        "agent.parent_notification.spawn",
        "agent.parent_notification.spawn_failed",
        session_id,
        &[
            "agent",
            "internal",
            "parent-notification",
            "--session-id",
            session_id,
            "--recipient-session-id",
            recipient_session_id,
            "--message",
            message,
        ],
    );
}

#[cfg(test)]
pub(super) fn spawn(_session_id: &str, _recipient_session_id: &str, _message: &str) {}

pub fn run(args: &ParentNotificationArgs) -> Result<()> {
    if let Err(error) = notify::notify(&args.recipient_session_id, &args.message, None, None) {
        tracing::warn!(
            event = "agent.parent_notification.delivery_failed",
            session = %args.session_id,
            recipient_session = %args.recipient_session_id,
            error = %error,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use rstest::rstest;

    use crate::commands::agent::AgentCommands;

    #[rstest]
    #[case::canonical("parent-notification")]
    #[case::legacy_alias("unreported-stop-notification")]
    fn parses_dash_prefixed_notification_message(#[case] command_name: &str) {
        let cli = crate::cli::Cli::try_parse_from([
            "a",
            "agent",
            command_name,
            "--session-id",
            "example-session",
            "--recipient-session-id",
            "example-parent",
            "--message",
            "- review needed",
        ])
        .expect("notification arguments should parse");

        let crate::cli::Commands::Agent(AgentCommands::Compatibility(
            super::super::compat::CompatCommands::ParentNotification(args),
        )) = cli.command
        else {
            panic!("CLI should parse a parent notification");
        };

        assert_eq!(
            (args.session_id, args.recipient_session_id, args.message,),
            (
                "example-session".to_string(),
                "example-parent".to_string(),
                "- review needed".to_string(),
            ),
        );
    }
}
