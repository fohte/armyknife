use anyhow::Result;

use super::super::cache::{self, CachedConversation};
use super::super::proposals::ProposalItem;
use super::super::questions::attach_question_request_if_present;
use super::super::routes::RouteLoaders;
use super::super::session_titles::resolve_peer_session_titles;
use super::super::{ConversationResponse, subagent_reports};
use super::{confirmed_queued_prompt_message_ids, supplement_skill_suggestions};
use crate::commands::agent::store::{AgentTodo, PermissionRequestData, WatchWebQueuedPrompt};
use crate::commands::agent::types::Session;

/// Inputs for bringing a cached conversation up to date for the current request.
pub(super) struct CachedRefresh<'a> {
    pub(super) session_id: &'a str,
    pub(super) session: &'a Session,
    pub(super) loaders: &'a RouteLoaders,
    pub(super) initial_epoch: bool,
    pub(super) mark_resolved_queued_prompts: bool,
    pub(super) permission_request_id: Option<&'a str>,
    pub(super) permission_data: Option<&'a PermissionRequestData>,
    pub(super) queued_prompts: &'a [WatchWebQueuedPrompt],
    pub(super) undelivered_prompt_ids: &'a [i64],
    pub(super) proposal_items: &'a [ProposalItem],
    pub(super) todos: &'a [AgentTodo],
}

impl CachedRefresh<'_> {
    pub(super) fn apply(
        &self,
        mut cached: CachedConversation,
        load_session: &mut impl FnMut(&str) -> Result<Option<Session>>,
    ) -> Result<ConversationResponse> {
        cached.conversation.initial_epoch = self.initial_epoch;
        let elapsed = cached.cached_at.elapsed().as_secs();
        for task in &mut cached.conversation.background_tasks {
            task.elapsed_seconds = task.elapsed_seconds.saturating_add(elapsed);
        }
        cache::refresh_image_availability(&mut cached.conversation);
        if let Some(path) = self.session.transcript_path.as_deref() {
            subagent_reports::add_descriptions(path, &mut cached.conversation.messages);
        }
        attach_question_request_if_present(
            &mut cached.conversation.messages,
            self.permission_request_id,
            self.permission_data,
        );
        supplement_skill_suggestions(&mut cached.conversation, self.session, self.loaders);
        resolve_peer_session_titles(&mut cached.conversation.messages, load_session)?;
        cached.conversation.update_metadata();
        cached.conversation.confirmed_queued_prompt_ids = confirmed_queued_prompt_message_ids(
            self.queued_prompts,
            &cached.resolved_queued_prompt_ids,
        );
        super::super::queued_prompt_delivery::apply_to_messages(
            &mut cached.conversation.messages,
            self.queued_prompts,
            self.undelivered_prompt_ids,
            &cached.resolved_queued_prompt_ids,
        );
        cached
            .conversation
            .background_tasks
            .extend(self.loaders.background_tasks(self.session_id)?);
        cached.conversation.pending_cards = super::super::pending_cards::own_pending_cards(
            self.session_id,
            &crate::commands::agent::watch_web::sessions::cached_session_display_name(self.session),
            &cached.conversation.messages,
            self.proposal_items,
            self.todos,
        );
        if self.mark_resolved_queued_prompts {
            cache::mark_resolved_queued_prompts(
                self.loaders,
                self.session_id,
                &cached.resolved_queued_prompt_ids,
            );
        }
        Ok(cached.conversation)
    }
}
