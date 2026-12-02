use crate::commands::agent::store::WatchWebActionEventKind;

pub(in crate::commands::agent::watch_web) const VIBE_MODE_ON_TAG: &str = "armyknife-vibe-mode-on";
pub(in crate::commands::agent::watch_web) const VIBE_MODE_OFF_TAG: &str = "armyknife-vibe-mode-off";
pub(in crate::commands::agent::watch_web) const TODO_COMPLETED_TAG: &str =
    "armyknife-todo-completed";
pub(in crate::commands::agent::watch_web) const TODO_REJECTED_TAG: &str = "armyknife-todo-rejected";
pub(in crate::commands::agent::watch_web) const DECISION_CHANGE_TAG: &str =
    "armyknife-decision-change";
pub(in crate::commands::agent::watch_web) const UNTIL_DONE_CONTINUE_TAG: &str =
    "armyknife-until-done-continue";
pub(in crate::commands::agent::watch_web) const LATER_UNTIL_DONE_STOP_MESSAGE: &str =
    "Stop working now and wait until you receive another message.";

const ACTION_MESSAGE_ID_PREFIX: &str = "armyknife-action:";

pub(in crate::commands::agent::watch_web) const VIBE_MODE_ON_NOTICE: &str =
    "watch-web からユーザーが vibe mode を on にしました。";
pub(in crate::commands::agent::watch_web) const VIBE_MODE_OFF_NOTICE: &str = "watch-web からユーザーが vibe mode を off にしました。祖先セッションから引き継いでいる場合、vibe mode は引き続き有効です。";

pub(in crate::commands::agent::watch_web) fn new_action_message_id() -> String {
    format!("{ACTION_MESSAGE_ID_PREFIX}{}", uuid::Uuid::new_v4())
}

pub(super) fn is_action_event_tag(tag: &str) -> bool {
    matches!(
        tag,
        TODO_COMPLETED_TAG
            | TODO_REJECTED_TAG
            | DECISION_CHANGE_TAG
            | VIBE_MODE_ON_TAG
            | VIBE_MODE_OFF_TAG
            | UNTIL_DONE_CONTINUE_TAG
    )
}

pub(in crate::commands::agent::watch_web) fn event_text_for_kind(
    kind: WatchWebActionEventKind,
    body: &str,
) -> String {
    match kind {
        WatchWebActionEventKind::VibeModeOn => "Vibe mode turned on".to_owned(),
        WatchWebActionEventKind::VibeModeOff => "Vibe mode turned off".to_owned(),
        WatchWebActionEventKind::TodoCompleted
        | WatchWebActionEventKind::TodoRejected
        | WatchWebActionEventKind::DecisionChange
        | WatchWebActionEventKind::LaterUntilDone => one_line(body),
        WatchWebActionEventKind::UntilDoneContinue => String::new(),
    }
}

pub(in crate::commands::agent::watch_web) fn later_until_done_event_text(
    event_data: &crate::commands::agent::store::WatchWebActionEventData,
) -> String {
    let targets = event_data
        .targets
        .iter()
        .map(|target| {
            if target.title.is_empty() {
                target.reference.as_str()
            } else {
                target.title.as_str()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("Later until {targets}")
}

pub(in crate::commands::agent::watch_web) fn message_content_for_kind(
    kind: WatchWebActionEventKind,
    event_text: &str,
) -> String {
    let (tag, body) = match kind {
        WatchWebActionEventKind::VibeModeOn => (VIBE_MODE_ON_TAG, VIBE_MODE_ON_NOTICE),
        WatchWebActionEventKind::VibeModeOff => (VIBE_MODE_OFF_TAG, VIBE_MODE_OFF_NOTICE),
        WatchWebActionEventKind::TodoCompleted => (TODO_COMPLETED_TAG, event_text),
        WatchWebActionEventKind::TodoRejected => (TODO_REJECTED_TAG, event_text),
        WatchWebActionEventKind::DecisionChange => (DECISION_CHANGE_TAG, event_text),
        WatchWebActionEventKind::UntilDoneContinue => (UNTIL_DONE_CONTINUE_TAG, event_text),
        WatchWebActionEventKind::LaterUntilDone => {
            return LATER_UNTIL_DONE_STOP_MESSAGE.to_owned();
        }
    };
    format!("<{tag}>{body}</{tag}>")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn until_done_continue_messages_are_hidden_from_the_conversation() {
        let message = "The blockers are done. Continue with the task.";
        let kind = WatchWebActionEventKind::UntilDoneContinue;

        assert_eq!(
            (
                is_action_event_tag(UNTIL_DONE_CONTINUE_TAG),
                event_text_for_kind(kind, message),
                message_content_for_kind(kind, message),
            ),
            (
                true,
                String::new(),
                format!("<{UNTIL_DONE_CONTINUE_TAG}>{message}</{UNTIL_DONE_CONTINUE_TAG}>"),
            ),
        );
    }
}
