use anyhow::{Result, anyhow};
use clap::{Args, Subcommand};

use super::error::CcError;
use super::watch_web;
use crate::shared::env_var::EnvVars;

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum MessageCommands {
    /// Print a Markdown link to the latest message
    Link(MessageLinkArgs),
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct MessageLinkArgs {
    /// Link to the latest user message instead of the latest assistant message
    #[arg(long = "user-message")]
    user_message: bool,
}

pub fn run(command: &MessageCommands) -> Result<()> {
    match command {
        MessageCommands::Link(args) => link(args),
    }
}

fn link(args: &MessageLinkArgs) -> Result<()> {
    let link = message_link_for_session(
        EnvVars::load().own_session_id(),
        args.user_message,
        watch_web::last_message_id,
    )?;
    println!("{link}");
    Ok(())
}

fn message_link_for_session(
    session_id: Option<String>,
    user_message: bool,
    load_message_id: impl FnOnce(&str, bool) -> Result<Option<String>>,
) -> Result<String> {
    let session_id = session_id.ok_or(CcError::SelfSessionUnknown)?;
    let message_id = load_message_id(&session_id, user_message)?;
    markdown_message_link(&session_id, message_id, user_message)
}

fn markdown_message_link(
    session_id: &str,
    message_id: Option<String>,
    user_message: bool,
) -> Result<String> {
    let message_kind = if user_message { "user" } else { "assistant" };
    let message_id = message_id.ok_or_else(|| {
        anyhow!("no {message_kind} message found in the current session transcript")
    })?;
    Ok(format!(
        "[message](?session={session_id}&message={message_id})"
    ))
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use rstest::rstest;

    use super::{markdown_message_link, message_link_for_session};
    use crate::cli::{Cli, Commands};
    use crate::commands::agent::{AgentCommands, MessageCommands};

    #[rstest]
    #[case::assistant_message(
        false,
        "fixture-assistant-message",
        "[message](?session=fixture-session&message=fixture-assistant-message)"
    )]
    #[case::user_message(
        true,
        "fixture-user-message",
        "[message](?session=fixture-session&message=fixture-user-message)"
    )]
    fn user_message_option_selects_and_links_the_latest_message(
        #[case] user_message: bool,
        #[case] message_id: &str,
        #[case] expected_link: &str,
    ) {
        let mut command = vec!["a", "agent", "message", "link"];
        if user_message {
            command.push("--user-message");
        }
        let cli = Cli::try_parse_from(command).unwrap();
        let Commands::Agent(AgentCommands::More(super::super::MoreCommands::Message(
            MessageCommands::Link(args),
        ))) = cli.command
        else {
            panic!("expected the message link command");
        };

        let mut selected = None;
        let link = message_link_for_session(
            Some("fixture-session".to_owned()),
            args.user_message,
            |session_id, selected_user_message| {
                selected = Some((session_id.to_owned(), selected_user_message));
                Ok(Some(message_id.to_owned()))
            },
        )
        .unwrap();

        assert_eq!(
            (link, selected),
            (
                expected_link.to_owned(),
                Some(("fixture-session".to_owned(), user_message)),
            ),
        );
    }

    #[rstest]
    #[case::assistant_message(
        "fixture-session",
        "fixture-assistant-message",
        false,
        "[message](?session=fixture-session&message=fixture-assistant-message)"
    )]
    #[case::user_message(
        "fixture-session",
        "fixture-user-message",
        true,
        "[message](?session=fixture-session&message=fixture-user-message)"
    )]
    fn markdown_message_links_are_path_relative(
        #[case] session_id: &str,
        #[case] message_id: &str,
        #[case] user_message: bool,
        #[case] expected: &str,
    ) {
        assert_eq!(
            markdown_message_link(session_id, Some(message_id.to_owned()), user_message).unwrap(),
            expected,
        );
    }

    #[rstest]
    #[case::assistant_message(
        false,
        "no assistant message found in the current session transcript"
    )]
    #[case::user_message(true, "no user message found in the current session transcript")]
    fn missing_message_returns_a_role_specific_error(
        #[case] user_message: bool,
        #[case] expected: &str,
    ) {
        assert_eq!(
            markdown_message_link("fixture-session", None, user_message)
                .err()
                .map(|error| error.to_string()),
            Some(expected.to_owned()),
        );
    }
}
