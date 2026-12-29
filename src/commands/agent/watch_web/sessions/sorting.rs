use super::{SessionView, TqTaskView};

fn compare_tasks(left: &Option<TqTaskView>, right: &Option<TqTaskView>) -> std::cmp::Ordering {
    match (left, right) {
        (Some(left), Some(right)) => left
            .priority_order
            .unwrap_or(usize::MAX)
            .cmp(&right.priority_order.unwrap_or(usize::MAX)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

pub(super) fn sort_session_views(sessions: &mut [SessionView]) {
    sessions.sort_by(|left, right| {
        left.category
            .cmp(&right.category)
            .then_with(|| compare_tasks(&left.task, &right.task))
            .then_with(|| right.updated_at.cmp(&left.updated_at))
            .then_with(|| left.id.cmp(&right.id))
    });
}

#[cfg(test)]
mod tests {
    use super::super::session_view;
    use super::*;
    use crate::commands::agent::watch_web::sessions::category::SessionCategory;
    use rstest::rstest;

    #[rstest]
    #[case::lower_priority_first(Some((Some(1), Some(0), 1)), Some((Some(0), Some(1), 2)), std::cmp::Ordering::Less)]
    #[case::unset_priority_before_deferred(Some((None, Some(2), 1)), Some((Some(-1), Some(3), 2)), std::cmp::Ordering::Less)]
    #[case::deferred_after_regular(Some((Some(-1), Some(4), 1)), Some((Some(0), Some(2), 2)), std::cmp::Ordering::Greater)]
    #[case::missing_order_after_known(Some((Some(1), None, 1)), Some((Some(-1), Some(4), 2)), std::cmp::Ordering::Greater)]
    #[case::same_priority_ties(Some((Some(1), Some(2), 1)), Some((Some(1), Some(2), 2)), std::cmp::Ordering::Equal)]
    #[case::taskless_last(Some((Some(1), Some(2), 1)), None, std::cmp::Ordering::Less)]
    fn compares_task_priority(
        #[case] left: Option<(Option<i32>, Option<usize>, u32)>,
        #[case] right: Option<(Option<i32>, Option<usize>, u32)>,
        #[case] expected: std::cmp::Ordering,
    ) {
        let to_task = |task: Option<(Option<i32>, Option<usize>, u32)>| {
            task.map(|(priority, priority_order, number)| TqTaskView {
                id: "task".to_string(),
                number,
                title: "task".to_string(),
                priority,
                is_closed: false,
                updated_at: None,
                priority_order,
            })
        };
        assert_eq!(compare_tasks(&to_task(left), &to_task(right)), expected);
    }

    #[rstest]
    #[case::category_then_priority(
        vec![
            session_view(
                "done",
                "done",
                SessionCategory::Done,
                Some((Some(0), Some(0), 1)),
                1,
                0,
            ),
            session_view(
                "working",
                "working",
                SessionCategory::InProgress,
                Some((Some(0), Some(0), 2)),
                1,
                0,
            ),
            session_view(
                "waiting",
                "waiting",
                SessionCategory::Waiting,
                Some((Some(0), Some(0), 3)),
                1,
                0,
            ),
            session_view(
                "later",
                "later",
                SessionCategory::Later,
                Some((Some(0), Some(0), 4)),
                1,
                0,
            ),
            session_view(
                "needs_low",
                "needs_low",
                SessionCategory::NeedsAction,
                Some((Some(2), Some(1), 3)),
                1,
                0,
            ),
            session_view(
                "needs_high",
                "needs_high",
                SessionCategory::NeedsAction,
                Some((Some(1), Some(0), 4)),
                1,
                0,
            ),
            session_view(
                "needs_without_task",
                "needs_without_task",
                SessionCategory::NeedsAction,
                None,
                0,
                0,
            ),
        ],
        vec!["needs_high", "needs_low", "needs_without_task", "later", "waiting", "working", "done"]
    )]
    #[case::unset_priority_between_regular_and_deferred(
        vec![
            session_view(
                "deferred",
                "deferred",
                SessionCategory::NeedsAction,
                Some((Some(-1), Some(4), 2)),
                1,
                0,
            ),
            session_view(
                "inbox",
                "inbox",
                SessionCategory::NeedsAction,
                Some((None, Some(3), 1)),
                1,
                0,
            ),
            session_view(
                "regular",
                "regular",
                SessionCategory::NeedsAction,
                Some((Some(0), Some(2), 3)),
                1,
                0,
            ),
        ],
        vec!["regular", "inbox", "deferred"]
    )]
    #[case::newest_same_priority_first(
        vec![
            session_view(
                "newer",
                "newer",
                SessionCategory::NeedsAction,
                Some((Some(1), Some(0), 1)),
                20,
                0,
            ),
            session_view(
                "older",
                "older",
                SessionCategory::NeedsAction,
                Some((Some(1), Some(0), 2)),
                10,
                0,
            ),
        ],
        vec!["newer", "older"]
    )]
    #[case::newest_without_task_first(
        vec![
            session_view("newer", "newer", SessionCategory::NeedsAction, None, 20, 0),
            session_view("older", "older", SessionCategory::NeedsAction, None, 10, 0),
        ],
        vec!["newer", "older"]
    )]
    #[case::id_breaks_equal_timestamps(
        vec![
            session_view(
                "session_b",
                "session_b",
                SessionCategory::NeedsAction,
                Some((Some(1), Some(0), 1)),
                20,
                0,
            ),
            session_view(
                "session_a",
                "session_a",
                SessionCategory::NeedsAction,
                Some((Some(1), Some(0), 2)),
                20,
                0,
            ),
        ],
        vec!["session_a", "session_b"]
    )]
    fn orders_session_rows(#[case] mut rows: Vec<SessionView>, #[case] expected_ids: Vec<&str>) {
        sort_session_views(&mut rows);

        assert_eq!(
            rows.into_iter()
                .map(|session| session.row.id)
                .collect::<Vec<_>>(),
            expected_ids
        );
    }
}
