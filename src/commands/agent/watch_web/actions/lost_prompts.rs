//! Messages that Codex may have dropped unnoticed, because the process whose senders waited for
//! them to be read has gone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;

use super::super::super::store::{self, held_prompts, held_prompts::UnreadPrompt};
use super::super::super::types::{Engine, Session};
use super::super::messages::queued_prompt_delivery::transcript_has_id_marker;
use super::{ActionRuntime, LiveActionRuntime};
use crate::commands::agent::codex_steer::RunningTurn;

const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// The unread Codex messages found on startup, kept until the turn that may still read them ends.
pub(super) struct LostPrompts {
    sessions_dir: PathBuf,
    pending: BTreeMap<String, Pending>,
}

struct Pending {
    session: Session,
    prompts: Vec<UnreadPrompt>,
    /// The turn that was running when first asked.
    turn_id: Option<String>,
    warned: bool,
}

impl LostPrompts {
    /// Must run before this process sends anything.
    pub(super) fn find(sessions_dir: &Path) -> Result<Self> {
        let mut pending = BTreeMap::new();
        for prompt in held_prompts::unread(sessions_dir)? {
            let Some(session) = store::load_session_from(sessions_dir, &prompt.session_id)? else {
                continue;
            };
            if session.engine != Engine::Codex || session.archived_at.is_some() {
                continue;
            }
            pending
                .entry(prompt.session_id.clone())
                .or_insert_with(|| Pending {
                    session,
                    prompts: Vec::new(),
                    turn_id: None,
                    warned: false,
                })
                .prompts
                .push(prompt);
        }
        Ok(Self {
            sessions_dir: sessions_dir.to_path_buf(),
            pending,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Settles the messages of every session whose turn has ended.
    pub(super) fn check(&mut self, runtime: &dyn ActionRuntime) {
        let sessions_dir = &self.sessions_dir;
        self.pending.retain(|session_id, pending| {
            match runtime.codex_running_turn(session_id) {
                RunningTurn::InProgress(turn_id) => {
                    // A different turn means that the remembered one has ended.
                    if *pending.turn_id.get_or_insert_with(|| turn_id.clone()) == turn_id {
                        return true;
                    }
                }
                RunningTurn::Idle => {}
                RunningTurn::Refused(error) => {
                    tracing::warn!(
                        session_id,
                        error = %format!("{error:#}"),
                        "leaving unread watch-web messages, because Codex refused to list turns"
                    );
                    return false;
                }
                RunningTurn::Unknown(error) => {
                    if !std::mem::replace(&mut pending.warned, true) {
                        tracing::warn!(
                            session_id,
                            error = %format!("{error:#}"),
                            "could not ask Codex for the running turn; asking again"
                        );
                    }
                    return true;
                }
            }
            for prompt in &pending.prompts {
                if let Err(error) = settle(sessions_dir, &pending.session, prompt) {
                    tracing::warn!(
                        session_id,
                        error = %format!("{error:#}"),
                        "failed to settle an unread watch-web message"
                    );
                }
            }
            false
        });
    }
}

/// Call only after the turn has ended, or a message read in between is taken for a dropped one.
fn settle(sessions_dir: &Path, session: &Session, prompt: &UnreadPrompt) -> Result<()> {
    // Without a transcript, a received message cannot be told from a dropped one.
    if session.transcript_path.is_none() {
        return Ok(());
    }
    let dropped = !transcript_has_id_marker(session, &prompt.message_id)?;
    if dropped {
        held_prompts::mark_undelivered(sessions_dir, &prompt.session_id, prompt.id)?;
    } else {
        // Keeps the next startup from reading the transcript again.
        held_prompts::mark_read(sessions_dir, &prompt.session_id, &prompt.message_id)?;
    }
    let deleted =
        held_prompts::delete_resend_source(sessions_dir, &prompt.session_id, &prompt.message_id)?;
    // An open conversation is not fetched again for a change to these rows alone.
    if dropped || deleted {
        store::touch_session_in(sessions_dir, &prompt.session_id)?;
    }
    Ok(())
}

/// Finds the lost messages now, and settles them in the background.
pub(in crate::commands::agent::watch_web) fn spawn_settle_lost_prompts(sessions_dir: &Path) {
    let mut lost = match LostPrompts::find(sessions_dir) {
        Ok(lost) => lost,
        Err(error) => {
            tracing::warn!(error = %format!("{error:#}"), "failed to find unread watch-web messages");
            return;
        }
    };
    let runtime: Arc<dyn ActionRuntime> = Arc::new(LiveActionRuntime);
    tokio::spawn(async move {
        while !lost.is_empty() {
            let runtime = Arc::clone(&runtime);
            let checked = tokio::task::spawn_blocking(move || {
                lost.check(runtime.as_ref());
                lost
            })
            .await;
            lost = match checked {
                Ok(lost) => lost,
                Err(error) => {
                    tracing::warn!(%error, "failed to check unread watch-web messages");
                    return;
                }
            };
            if !lost.is_empty() {
                // A Codex interrupt emits no hook or store change, and no subscription to the thread is
                // held, so this polls, only while a message is left.
                // ast-grep-ignore: no-polling-timer
                tokio::time::sleep(POLL_INTERVAL).await;
            }
        }
    });
}
