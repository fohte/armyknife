use std::collections::HashSet;

use anyhow::Result;

use crate::shared::worktree_delete::discard::{
    ConfirmedDiscard, ConfirmedDiscards, DiscardMismatchError, DiscardVerificationError,
};

pub(super) fn discard_session_ids_are_closing(
    discards: &ConfirmedDiscards,
    closing_session_ids: &HashSet<String>,
) -> bool {
    discards
        .keys()
        .all(|session_id| closing_session_ids.contains(session_id))
}

pub(super) fn take_confirmed_discard(
    discards: &mut Option<ConfirmedDiscards>,
    session_id: &str,
) -> Option<ConfirmedDiscard> {
    discards
        .as_mut()
        .and_then(|discards| discards.remove(session_id))
}

pub(super) fn ensure_confirmed_discard_matches_target(
    discard: Option<&ConfirmedDiscard>,
    has_linked_worktree: bool,
) -> Result<()> {
    if discard.is_some() && !has_linked_worktree {
        return Err(DiscardMismatchError::new(DiscardVerificationError::TargetChanged).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::unplanned_descendant(&["former-child"], &["parent"], false)]
    #[case::descendant_subset(&["child"], &["parent", "child"], true)]
    #[case::parent_only(&["parent"], &["parent", "child"], true)]
    fn discard_keys_must_belong_to_sessions_planned_for_close(
        #[case] discard_ids: &[&str],
        #[case] closing_ids: &[&str],
        #[case] expected: bool,
    ) {
        let discards = ConfirmedDiscards::from_iter(
            discard_ids
                .iter()
                .map(|session_id| (session_id.to_string(), confirmed_discard())),
        );
        let closing_session_ids = closing_ids
            .iter()
            .map(|session_id| session_id.to_string())
            .collect::<HashSet<_>>();

        assert_eq!(
            discard_session_ids_are_closing(&discards, &closing_session_ids),
            expected,
        );
    }

    #[test]
    fn confirmed_discards_are_taken_by_their_session_ids() {
        let child_discard = confirmed_discard();
        let mut discards = Some(ConfirmedDiscards::from([(
            "child".to_string(),
            child_discard.clone(),
        )]));

        let parent_discard = take_confirmed_discard(&mut discards, "parent");
        let matched_child_discard = take_confirmed_discard(&mut discards, "child");
        let no_discard_entries_remain = discards.is_some_and(|discards| discards.is_empty());

        assert_eq!(
            (
                parent_discard,
                matched_child_discard,
                no_discard_entries_remain,
            ),
            (None, Some(child_discard), true),
        );
    }

    #[rstest]
    #[case::no_linked_worktree(false, false)]
    #[case::linked_worktree(true, true)]
    fn confirmed_discard_requires_its_linked_worktree(
        #[case] has_linked_worktree: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(
            ensure_confirmed_discard_matches_target(
                Some(&confirmed_discard()),
                has_linked_worktree,
            )
            .is_ok(),
            expected,
        );
    }

    fn confirmed_discard() -> ConfirmedDiscard {
        ConfirmedDiscard {
            path: "/worktrees/example".to_string(),
            branch: Some("feature/example".to_string()),
            changes: Vec::new(),
            commits: Vec::new(),
        }
    }
}
