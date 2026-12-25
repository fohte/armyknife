//! What a delivered message changes besides its own row.

use std::path::PathBuf;

use chrono::{DateTime, Utc};

use super::super::super::store;
use super::run_blocking;

pub(super) async fn record_delivery(
    sessions_dir: PathBuf,
    session_id: &str,
    queued_prompt_id: i64,
    receiver_pid: Option<u32>,
    sent_at: DateTime<Utc>,
) {
    if let Some(receiver_pid) = receiver_pid {
        let update_session_id = session_id.to_owned();
        let receiver_sessions_dir = sessions_dir.clone();
        if let Err(error) = run_blocking(move || {
            store::set_watch_web_queued_prompt_receiver_pid_from(
                &receiver_sessions_dir,
                &update_session_id,
                queued_prompt_id,
                receiver_pid,
            )
        })
        .await
        {
            tracing::warn!(
                session_id,
                error = %error.message,
                "failed to save the receiving process for a watch-web queued prompt"
            );
        }
    }
    let update_session_id = session_id.to_owned();
    if let Err(error) = run_blocking(move || {
        store::update_session_in(&sessions_dir, &update_session_id, |session| {
            if session
                .last_prompted_at
                .is_some_and(|last_prompted_at| last_prompted_at > sent_at)
            {
                return false;
            }
            session.last_prompted_at = Some(sent_at);
            true
        })
    })
    .await
    {
        tracing::warn!(
            session_id,
            error = %error.message,
            "failed to save the prompt timestamp after delivering a watch-web message"
        );
    }
}

pub(super) async fn clear_until_done_wait(sessions_dir: PathBuf, session_id: &str) {
    let wait_session_id = session_id.to_owned();
    if let Err(error) = run_blocking(move || {
        store::clear_watch_web_until_done_wait_from(&sessions_dir, &wait_session_id)
    })
    .await
    {
        tracing::warn!(
            session_id,
            error = %error.message,
            "failed to clear until-done wait after delivering a watch-web message"
        );
    }
}
