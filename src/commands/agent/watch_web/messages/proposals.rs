use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::Serialize;

use super::items::is_pending_card;
use super::{ChatItem, UserContentPart};
use crate::commands::agent::proposal::{ProposalAnswer, ProposalBody, ProposalOption};
use crate::commands::agent::store::AgentProposal;
use crate::commands::agent::watch_web::attachments::attached_file_names;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProposalItem {
    pub(super) seq: i64,
    pub(super) created_at: DateTime<Utc>,
    pub(super) item: ChatItem,
}

pub(super) fn proposal_chat_item(proposal: &AgentProposal) -> Result<ProposalItem> {
    let body: ProposalBody = serde_json::from_str(&proposal.body)
        .with_context(|| format!("parsing proposal {} body", proposal.seq))?;
    let answer: Option<ProposalAnswer> = proposal
        .answer
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .with_context(|| format!("parsing proposal {} answer", proposal.seq))?;
    Ok(ProposalItem {
        seq: proposal.seq,
        created_at: proposal.created_at,
        item: ChatItem::Proposal {
            seq: proposal.seq,
            title: body.title,
            summary: body.summary,
            options: body.options,
            answer,
            resolved: proposal.resolved_at.is_some(),
            resolution: proposal.resolution,
            session_ended_at: super::session_ended_at(
                proposal.withdrawal_reason,
                proposal.resolved_at.as_ref(),
            ),
            comment: proposal.comment.clone(),
        },
    })
}

/// The first line of the message that answers a proposal.
pub(in crate::commands::agent::watch_web) fn proposal_answer_heading(
    seq: i64,
    title: &str,
    choice_label: Option<&str>,
) -> String {
    match choice_label {
        Some(label) => format!("proposal-{seq} {title} chose {label}"),
        None => format!("proposal-{seq} {title}: none of the options fit. Propose another option."),
    }
}

/// The parts of a message that answers a proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct SentProposalAnswer {
    pub(super) seq: i64,
    pub(super) title: String,
    pub(super) choice: Option<String>,
    pub(super) comment: Option<String>,
    /// The names of the attached files that are not images.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) files: Vec<String>,
}

/// The sent message carries no ID of the answer, so it is recognized by its first line.
pub(super) fn sent_proposal_answer(
    message: &ChatItem,
    proposals: &[ProposalItem],
) -> Option<SentProposalAnswer> {
    let text = match message {
        ChatItem::User {
            text, from: None, ..
        } => text,
        ChatItem::QueuedUser {
            content,
            from: None,
            ..
        } => match content.as_slice() {
            [UserContentPart::Text { text }] => text,
            _ => return None,
        },
        _ => return None,
    };
    if !text.starts_with("proposal-") {
        return None;
    }
    proposals.iter().find_map(|proposal| {
        let ChatItem::Proposal {
            seq,
            title,
            options,
            answer: Some(answer),
            ..
        } = &proposal.item
        else {
            return None;
        };
        let choice = match answer.choice {
            Some(choice) => Some(options.get(choice)?.label.as_str()),
            None => None,
        };
        let rest = text
            .strip_prefix(&proposal_answer_heading(*seq, title, choice))?
            .trim_end();
        matches!(rest.as_bytes(), [] | [b'\n', b'\n', ..]).then(|| SentProposalAnswer {
            seq: *seq,
            title: title.clone(),
            choice: choice.map(str::to_owned),
            comment: answer
                .comment
                .clone()
                .filter(|comment| !comment.trim().is_empty()),
            files: attached_file_names(rest, answer.comment.as_deref()),
        })
    })
}

/// What a reference to a proposal shows.
pub(in crate::commands::agent::watch_web) struct ProposalSummary {
    pub(in crate::commands::agent::watch_web) title: String,
    pub(in crate::commands::agent::watch_web) options: Vec<ProposalOption>,
    pub(in crate::commands::agent::watch_web) choice: Option<usize>,
    pub(in crate::commands::agent::watch_web) waiting: bool,
}

pub(in crate::commands::agent::watch_web) fn proposal_summary(
    proposal: &AgentProposal,
) -> Result<ProposalSummary> {
    let item = proposal_chat_item(proposal)?.item;
    let waiting = is_pending_card(&item);
    let ChatItem::Proposal {
        title,
        options,
        answer,
        ..
    } = item
    else {
        bail!("proposal {} is not a proposal item", proposal.seq);
    };
    Ok(ProposalSummary {
        title,
        options,
        choice: answer.and_then(|answer| answer.choice),
        waiting,
    })
}

#[cfg(test)]
mod answer_tests;

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use rstest::rstest;

    use super::{ProposalItem, proposal_chat_item};
    use crate::commands::agent::store::{AgentProposal, ProposalResolution, WithdrawalReason};
    use crate::commands::agent::watch_web::messages::ChatItem;

    fn timestamp(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .expect("test timestamp should parse")
            .with_timezone(&Utc)
    }

    #[rstest]
    #[case::session_ended(
        Some(WithdrawalReason::SessionEnded),
        Some(ProposalResolution::Withdrawn),
        None,
        Some("2026-06-01T12:06:00+00:00")
    )]
    #[case::worktree_cleanup(
        Some(WithdrawalReason::WorktreeCleanup),
        Some(ProposalResolution::Withdrawn),
        None,
        None
    )]
    #[case::manual(
        Some(WithdrawalReason::Manual),
        Some(ProposalResolution::Withdrawn),
        None,
        None
    )]
    #[case::legacy_null(None, Some(ProposalResolution::Withdrawn), None, None)]
    #[case::completed(None, None, Some(r#"{"choice":0,"comment":null}"#), None)]
    fn proposal_chat_item_shows_session_end_time_only_for_session_end_withdrawals(
        #[case] withdrawal_reason: Option<WithdrawalReason>,
        #[case] resolution: Option<ProposalResolution>,
        #[case] answer: Option<&str>,
        #[case] expected_session_ended_at: Option<&str>,
    ) {
        let resolved_at = timestamp("2026-06-01T12:06:00Z");
        let proposal = AgentProposal {
            session_id: "fixture-session".to_string(),
            seq: 1,
            body: r#"{"title":"Choose a response","summary":null,"options":[{"label":"Option A","description":null,"pros":[],"cons":[],"recommended":false}]}"#.to_string(),
            created_at: timestamp("2026-06-01T12:01:00Z"),
            answer: answer.map(str::to_string),
            resolved_at: Some(resolved_at),
            resolution,
            withdrawal_reason,
            comment: None,
        };

        let actual = proposal_chat_item(&proposal).expect("proposal should parse");

        assert_eq!(
            actual.item,
            ChatItem::Proposal {
                seq: 1,
                title: "Choose a response".to_string(),
                summary: None,
                options: vec![crate::commands::agent::proposal::ProposalOption {
                    label: "Option A".to_string(),
                    description: None,
                    pros: Vec::new(),
                    cons: Vec::new(),
                    recommended: false,
                }],
                answer: answer.map(|_| crate::commands::agent::proposal::ProposalAnswer {
                    choice: Some(0),
                    comment: None,
                }),
                resolved: true,
                resolution,
                session_ended_at: expected_session_ended_at.map(str::to_string),
                comment: None,
            },
        );
    }

    #[test]
    fn proposal_chat_item_keeps_creation_time_for_timeline_placement() {
        let proposal = AgentProposal {
            session_id: "fixture-session".to_string(),
            seq: 1,
            body: r#"{"title":"Choose a response","summary":null,"options":[{"label":"Option A","description":null,"pros":[],"cons":[],"recommended":false}]}"#.to_string(),
            created_at: timestamp("2026-06-01T12:01:00Z"),
            answer: Some(r#"{"choice":0,"comment":null}"#.to_string()),
            resolved_at: Some(timestamp("2026-06-01T12:06:00Z")),
            resolution: None,
            withdrawal_reason: None,
            comment: None,
        };

        let actual = proposal_chat_item(&proposal).expect("proposal should parse");

        assert_eq!(
            actual,
            ProposalItem {
                seq: 1,
                created_at: timestamp("2026-06-01T12:01:00Z"),
                item: ChatItem::Proposal {
                    seq: 1,
                    title: "Choose a response".to_string(),
                    summary: None,
                    options: vec![crate::commands::agent::proposal::ProposalOption {
                        label: "Option A".to_string(),
                        description: None,
                        pros: Vec::new(),
                        cons: Vec::new(),
                        recommended: false,
                    }],
                    answer: Some(crate::commands::agent::proposal::ProposalAnswer {
                        choice: Some(0),
                        comment: None,
                    }),
                    resolved: true,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
        );
    }
}
