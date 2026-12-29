use super::*;

/// What the views take from beyond the snapshot.
pub(super) struct SessionViewDetails {
    pub(super) until_done_state: until_done::UntilDoneState,
    pub(super) task_metadata: SessionTaskMetadata,
    pub(super) pull_requests: HashMap<String, Vec<SessionPullRequestInfo>>,
    pub(super) question_previews: HashMap<String, String>,
    /// `None` leaves `waitingItems` and `readyToMergeSince` out of the views.
    pub(super) permission_requests: Option<HashMap<String, store::PermissionRequestData>>,
}

/// Builds the list-shaped views of `response_sessions`.
pub(super) async fn session_views<S: SessionSource>(
    source: &S,
    snapshot: &SessionSnapshot,
    response_sessions: &[Session],
    repo_by_id: &HashMap<String, String>,
    details: SessionViewDetails,
) -> Result<Vec<SessionView>, StatusCode> {
    let SessionViewDetails {
        until_done_state,
        task_metadata,
        pull_requests,
        question_previews,
        permission_requests,
    } = details;
    let turn_kinds = user_turns(response_sessions.iter(), &snapshot.agent_config)
        .into_iter()
        .map(|turn| (turn.session.session_id.as_str(), turn.kind))
        .collect::<HashMap<_, _>>();
    let sessions_for_review_documents = response_sessions.to_vec();
    let review_documents = tokio::task::spawn_blocking(move || {
        super::super::review_document::open_review_documents(&sessions_for_review_documents)
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "failed to resolve review document state");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let vibe_modes = session_vibe_modes(snapshot, response_sessions, repo_by_id).await?;
    let title_ids = response_sessions
        .iter()
        .flat_map(|session| {
            std::iter::once(session.session_id.as_str())
                .chain(session.ancestor_session_ids.last().map(String::as_str))
        })
        .collect::<HashSet<_>>();
    let title_sessions = snapshot
        .all_sessions
        .iter()
        .filter(|session| title_ids.contains(session.session_id.as_str()))
        .map(|session| session.as_ref().clone())
        .collect::<Vec<_>>();
    let title_by_id = source
        .resolve_session_titles(&title_sessions)
        .await
        .map_err(|error| {
            tracing::error!(%error, "failed to resolve session titles");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let response_session_ids = response_sessions
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    let agent_response_timestamps = source
        .agent_response_timestamps(&response_session_ids)
        .await
        .map_err(|error| {
            tracing::error!(%error, "failed to resolve session response timestamps");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    // Only the session list carries what awaits the user.
    let ready_to_merge = permission_requests
        .as_ref()
        .map(|_| {
            ready_to_merge_sessions(
                response_sessions,
                &vibe_modes,
                &snapshot.closed_session_ids,
                &pull_requests,
            )
        })
        .unwrap_or_default();
    let now = source.now();
    let agent_response_timestamps = &agent_response_timestamps;
    let session_revisions = &snapshot.session_revisions;
    let state_by_id = snapshot
        .web_states
        .iter()
        .map(|state| (state.session_id.clone(), state))
        .collect::<HashMap<_, _>>();
    let unanswered_proposal_titles = &snapshot.unanswered_proposal_titles;
    let unanswered_todo_titles = &snapshot.unanswered_todo_titles;
    let pending_card_revisions = &snapshot.pending_card_revisions;
    let tree_related_session_ids = session_tree_related_ids(&snapshot.all_sessions);
    Ok(response_sessions
        .iter()
        .zip(vibe_modes)
        .map(|(session, vibe_mode)| {
            let until_done_state = until_done_state.for_session(&session.session_id);
            let tasks = task_metadata
                .links
                .get(&session.session_id)
                .into_iter()
                .flatten()
                .map(|task| TqTaskView {
                    id: task.task_id.clone(),
                    number: task.task_number,
                    title: task.task_title.clone(),
                    priority: task_metadata
                        .priorities
                        .get(&task.task_id)
                        .copied()
                        .flatten(),
                    is_closed: task.is_closed,
                    updated_at: task_metadata.updated_at.get(&task.task_id).cloned(),
                    priority_order: task_metadata.priority_order.get(&task.task_id).copied(),
                })
                .collect::<Vec<_>>();
            let state = state_by_id.get(&session.session_id).copied();
            let task = primary_task_id(
                state.and_then(|state| state.primary_task_id.as_deref()),
                tasks.iter().map(|task| task.id.as_str()),
            )
            .and_then(|primary_task_id| tasks.iter().find(|task| task.id == primary_task_id))
            .cloned();
            let parent = session
                .ancestor_session_ids
                .last()
                .map(|id| ParentSessionView {
                    id: id.clone(),
                    title: title_by_id.get(id).cloned(),
                });
            let repo = repo_by_id
                .get(&session.session_id)
                .cloned()
                .unwrap_or_default();
            let parent_project =
                resolve_parent_project(&session.ancestor_session_ids, &task_metadata, repo_by_id);
            let task_project = task
                .as_ref()
                .and_then(|task| task_metadata.task_projects.get(&task.id));
            let session_pull_request_infos = pull_requests
                .get(&session.session_id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let pull_request = current_branch_pull_request(session_pull_request_infos)
                .map(session_pull_request_view);
            let session_pull_requests = session_pull_request_infos
                .iter()
                .map(|info| {
                    let id = normalized_pull_request_key(
                        &info.owner,
                        &info.repo,
                        info.progress.pull_request.number,
                    );
                    SessionPullRequestView {
                        ready_to_merge_since: info.progress.ready_to_merge_since.filter(|_| {
                            ready_to_merge.get(&id) == Some(&session.session_id.as_str())
                        }),
                        ..session_pull_request_view(info)
                    }
                })
                .collect::<Vec<_>>();

            let turn = turn_kinds.get(session.session_id.as_str()).copied();
            let is_waiting_for_crit_review = turn == Some(UserTurnKind::Crit);
            let display_status = session.display_status();
            let has_running_background_task = display_status == DisplayStatus::Background;
            let agent_status_state = session
                .agent_status
                .as_ref()
                .map(|status| snapshot.agent_config.status_state(&status.kind));
            let agent_is_waiting = session.has_turn_ended()
                && agent_status_state == Some(config::AgentStatusState::Waiting);
            let proposal_title = unanswered_proposal_titles.get(&session.session_id);
            let todo_title = unanswered_todo_titles.get(&session.session_id);
            let folded_todo_summary = snapshot.folded_todo_summaries.get(&session.session_id);
            let until_done_needs_action =
                until_done_state.needs_action && !session.is_turn_running();
            let needs_action =
                proposal_title.is_some() || todo_title.is_some() || until_done_needs_action;
            let blocker_summary = summarize_task_blockers(
                task.as_ref().map(|task| task.id.as_str()),
                &task_metadata.blockers,
            );
            let until_done_targets =
                until_done_targets_for_session(state, task.as_ref().map(|task| task.id.as_str()));
            let category_blocker_summary = until_done_targets
                .map(|targets| summarize_target_blockers(&blocker_summary.blockers, targets))
                .unwrap_or_else(|| SessionBlockerSummary {
                    blockers: Vec::new(),
                    waiting_count: None,
                    failed_count: 0,
                });
            let waiting_for_blocker_count = blocker_summary.waiting_count;
            let (category, category_when_not_later) = categories_for_with_todo_later(
                session,
                TodoLaterCategoryContext {
                    turn,
                    needs_action,
                    has_folded_todo: folded_todo_summary.is_some(),
                    has_running_background_task,
                    agent_status_state,
                    state,
                    now,
                },
            );
            let stored_items = snapshot
                .stored_waiting_items
                .get(&session.session_id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let documents = review_documents
                .get(&session.session_id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let asks_since_until_done = state.is_some_and(|state| {
                until_done::asks_since_registration(
                    state,
                    session,
                    turn,
                    agent_status_state,
                    stored_items
                        .iter()
                        .map(|item| Some(item.since))
                        .chain(documents.iter().map(|document| document.since)),
                )
            });
            let (mut category, mut category_when_not_later) = categories_with_blockers(
                category,
                category_when_not_later,
                &category_blocker_summary,
                asks_since_until_done,
                until_done_targets.is_some(),
                state.is_some_and(|state| state.blocker_later_disabled),
                session.is_turn_running(),
            );
            (category, category_when_not_later) = until_done::needs_action_categories(
                category,
                category_when_not_later,
                until_done_needs_action,
            );
            let waiting = agent_is_waiting && category_when_not_later == SessionCategory::Waiting;
            let crit_url = session.crit_urls.last().cloned();
            let crit_exposed_url = crit_url.as_ref().and_then(|url| {
                session
                    .web_uis
                    .iter()
                    .find(|web_ui| web_ui.url == *url)
                    .and_then(|web_ui| web_ui.exposed_url.clone())
            });
            let web_uis = session
                .web_uis
                .iter()
                .filter(|web_ui| web_ui.name != "crit" && crit_url.as_ref() != Some(&web_ui.url))
                .cloned()
                .chain(crit_url.as_ref().map(|url| WebUiRegistration {
                    name: "crit".to_owned(),
                    url: url.clone(),
                    exposed_url: crit_exposed_url,
                }))
                .collect();
            let kind = kind_for_with_todo(
                session,
                turn,
                proposal_title.is_some(),
                todo_title.is_some(),
                folded_todo_summary.is_some(),
                has_running_background_task,
            );
            let title = title_by_id
                .get(&session.session_id)
                .cloned()
                .unwrap_or_default();
            let preview = question_previews
                .get(&session.session_id)
                .cloned()
                .or_else(|| proposal_title.cloned())
                .or_else(|| todo_title.cloned())
                .or_else(|| folded_todo_summary.and_then(|summary| summary.first_title.clone()))
                .or_else(|| session.last_message.clone());
            let last_conversation_activity_at = std::iter::once(&session.created_at)
                .chain(session.last_prompted_at.iter())
                .chain(agent_response_timestamps.get(&session.session_id))
                .max()
                .copied()
                .unwrap_or(session.created_at);
            let elapsed_seconds = now
                .signed_duration_since(last_conversation_activity_at)
                .num_seconds()
                .max(0) as u64;
            let waiting_items = permission_requests
                .as_ref()
                .map(|permission_requests| {
                    waiting_items(WaitingContext {
                        session,
                        display_status,
                        turn,
                        category_when_not_later,
                        last_activity_at: last_conversation_activity_at,
                        stored: stored_items,
                        documents,
                        permission_requests,
                        question_preview: question_previews.get(&session.session_id),
                    })
                })
                .unwrap_or_default();
            let unlisted_waiting_items = permission_requests
                .as_ref()
                .map(|_| {
                    unlisted_waiting_items(
                        session,
                        display_status,
                        last_conversation_activity_at,
                        snapshot
                            .folded_todo_waiting_items
                            .get(&session.session_id)
                            .map(Vec::as_slice)
                            .unwrap_or_default(),
                    )
                })
                .unwrap_or_default();
            let work_type_view = snapshot
                .work_type_views_by_id
                .get(&session.session_id)
                .cloned()
                .unwrap_or_default();
            SessionView {
                row: SessionRowView::new(
                    session,
                    SessionRowDetails {
                        category,
                        kind,
                        work_type_view,
                        title,
                        preview,
                        elapsed_seconds,
                        task,
                        repo: repo.clone(),
                        vibe_mode,
                    },
                ),
                is_paused: session.status == SessionStatus::Paused,
                is_ended: (session.status == SessionStatus::Ended).then_some(true),
                is_archived: session.archived_at.is_some(),
                is_closed: snapshot.closed_session_ids.contains(&session.session_id),
                is_sweep_signaled: session.sweep_signaled,
                last_reply_line: session.last_message.as_deref().and_then(first_line),
                activity_status: if waiting {
                    SessionActivityStatus::Waiting
                } else if session.is_turn_running() {
                    SessionActivityStatus::Working
                } else {
                    SessionActivityStatus::Stopped
                },
                waiting_reason: if agent_is_waiting
                    && (category_when_not_later == SessionCategory::Waiting
                        || is_waiting_for_crit_review)
                {
                    session
                        .agent_status
                        .as_ref()
                        .map(|status| status.note.trim())
                        .filter(|reason| !reason.is_empty())
                        .map(str::to_string)
                } else {
                    None
                },
                waiting_for_background_tasks: session.status == SessionStatus::Stopped
                    && has_running_background_task
                    && category_when_not_later == SessionCategory::Waiting,
                running_task_counts: RunningTaskCounts::new(
                    session,
                    snapshot
                        .registry_task_counts
                        .get(&session.session_id)
                        .copied()
                        .unwrap_or_default(),
                ),
                category_when_not_later,
                updated_at: session.updated_at,
                unread: display_status == DisplayStatus::UnreadStopped,
                tasks,
                branch: session
                    .pr_context
                    .as_ref()
                    .map(|context| context.branch.clone()),
                worktree_path: session
                    .pr_context
                    .as_ref()
                    .and_then(|context| context.worktree_path.clone()),
                can_open_in_terminal: session.tmux_info.is_some(),
                project: resolve_project(parent_project, task_project.map(String::as_str), &repo),
                parent,
                has_session_tree: tree_related_session_ids.contains(&session.session_id),
                ancestor_session_ids: session.ancestor_session_ids.clone(),
                launch_id: session.launch_id.clone(),
                pull_request,
                pull_requests: session_pull_requests,
                crit_url,
                is_waiting_for_crit_review,
                web_uis,
                later_until: state.and_then(|state| state.later_until),
                agent_wait: session
                    .agent_status
                    .as_ref()
                    .filter(|_| agent_is_waiting)
                    .and_then(|status| status.wait.as_ref())
                    .and_then(AgentWaitView::new),
                until_done_needs_action: until_done_state.needs_action,
                until_done: SessionUntilDoneView::new(
                    state,
                    &task_metadata.blockers,
                    until_done_state.result,
                ),
                blockers: blocker_summary.blockers,
                waiting_for_blocker_count,
                is_today: state.is_some_and(|state| state.is_today),
                compacting_started_at: state.and_then(|state| state.compacting_started_at),
                compaction_estimate_seconds: state.and_then(|state| {
                    state
                        .compacting_started_at
                        .and(state.compaction_estimate_seconds)
                }),
                restart_when_idle: state.is_some_and(|state| state.restart_when_idle),
                todo_later_count: snapshot
                    .folded_todo_summaries
                    .get(&session.session_id)
                    .map_or(0, |summary| summary.count),
                todo_later_title: snapshot
                    .folded_todo_summaries
                    .get(&session.session_id)
                    .and_then(|summary| summary.first_title.clone()),
                pending_card_revision: pending_card_revisions.get(&session.session_id).cloned(),
                review_document_ids: documents
                    .iter()
                    .map(|document| document.id.clone())
                    .collect(),
                waiting_items,
                unlisted_waiting_items,
                rev: session_revisions
                    .get(&session.session_id)
                    .copied()
                    .unwrap_or_default(),
            }
        })
        .collect())
}
