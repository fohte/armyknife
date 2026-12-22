use chrono::{DateTime, Utc};

pub(crate) fn created_at_is_at_or_after_attempt(
    created_at: &DateTime<Utc>,
    started_at: &DateTime<Utc>,
) -> bool {
    created_at.timestamp() >= started_at.timestamp()
}
