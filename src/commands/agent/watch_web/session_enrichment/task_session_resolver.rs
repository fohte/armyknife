use std::collections::HashSet;
use std::sync::Arc;

use super::{FetchFuture, detected_tq_client};

pub(super) type TaskSessionResolver =
    Arc<dyn Fn(HashSet<String>) -> FetchFuture<HashSet<String>> + Send + Sync>;

pub(super) fn new_task_session_resolver() -> TaskSessionResolver {
    Arc::new(|task_ids| {
        Box::pin(async move {
            let Some(client) = detected_tq_client().await? else {
                return Err("tq client is unavailable".to_string());
            };
            client
                .list_task_sessions(&task_ids)
                .await
                .map_err(|error| error.to_string())
        })
    })
}
