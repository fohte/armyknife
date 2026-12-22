use chrono::{DateTime, Utc};

pub(crate) fn created_at_is_at_or_after_attempt(
    created_at: &DateTime<Utc>,
    started_at: &DateTime<Utc>,
) -> bool {
    // GitHub exposes comment creation times only at whole-second precision.
    created_at.timestamp() >= started_at.timestamp()
}
