import { useEffect } from 'react'

import {
  type AsyncAction,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { isPullRequestMergeable } from '#components/session-pull-requests'
import type { InboxItem } from '#inbox-items'
import {
  findSessionPullRequest,
  isMergeActionOf,
  pullRequestIdentity,
} from '#pull-request-merge-action'
import type { Session } from '#types'

type PendingMergeRetryNavigationOptions = {
  isMobile: boolean
  view: 'inbox' | 'board'
  selectedId: string | null
  conversationOpen: boolean
  newSessionMode: 'form' | 'palette' | null
  // Whether something else stands where the conversation would be.
  conversationReplaced?: boolean
  // The Inbox item on screen, which can confirm the merge of its own PR.
  shownItem?: InboxItem | null
  sessions: readonly Session[]
  openSessionInInbox: (id: string) => void
}

type ConversationVisibility = Pick<
  PendingMergeRetryNavigationOptions,
  | 'isMobile'
  | 'view'
  | 'selectedId'
  | 'conversationOpen'
  | 'newSessionMode'
  | 'conversationReplaced'
>

function isConversationVisibleFor(
  sessionId: string,
  {
    isMobile,
    view,
    selectedId,
    conversationOpen,
    newSessionMode,
    conversationReplaced,
  }: ConversationVisibility,
) {
  return (
    view === 'inbox' &&
    selectedId === sessionId &&
    newSessionMode === null &&
    (!isMobile || conversationOpen) &&
    conversationReplaced !== true
  )
}

export function usePendingMergeRetryNavigation({
  isMobile,
  view,
  selectedId,
  conversationOpen,
  newSessionMode,
  conversationReplaced = false,
  shownItem = null,
  sessions,
  openSessionInInbox,
}: PendingMergeRetryNavigationOptions) {
  const actionFeedback = useOptionalAsyncActionFeedback()
  const pendingAction = actionFeedback?.actions.find(
    (action) =>
      actionFeedback.pendingMergeRetryActionIds.includes(action.id) &&
      action.kind === 'merge' &&
      action.status === 'mergeFailed',
  )
  const pendingCommandOutputAction = actionFeedback?.actions.find(
    (action) =>
      actionFeedback.pendingCommandOutputActionIds.includes(action.id) &&
      action.kind === 'command',
  )
  const activeRetryActionId =
    actionFeedback?.activeMergeRetryConfirmationActionId ?? null
  const activeRetryAction = actionFeedback?.actions.find(
    (action) => action.id === activeRetryActionId,
  )
  const visibility = {
    isMobile,
    view,
    selectedId,
    conversationOpen,
    newSessionMode,
    conversationReplaced,
  }
  // The action's pull request, as held by the conversation or item on screen.
  const findPullRequestOnScreen = (action: AsyncAction) => {
    const findIn = (sessionId: string) => {
      const session = sessions.find(({ id }) => id === sessionId)
      return session === undefined
        ? undefined
        : findSessionPullRequest(session, {
            number: action.pullRequestNumber ?? 0,
            owner: action.pullRequestOwner,
            repo: action.pullRequestRepo,
          })
    }
    if (
      selectedId !== null &&
      isConversationVisibleFor(selectedId, visibility)
    ) {
      return findIn(selectedId)
    }
    return shownItem?.pullRequest !== undefined &&
      isMergeActionOf(
        action,
        pullRequestIdentity(shownItem.pullRequest, shownItem.session.repo),
      )
      ? findIn(shownItem.session.id)
      : undefined
  }
  // Whether the screen already shows something that can confirm the retry.
  const isConfirmableHere = (action: AsyncAction) =>
    isConversationVisibleFor(action.sessionId, visibility) ||
    findPullRequestOnScreen(action) !== undefined

  useEffect(() => {
    if (
      activeRetryAction !== undefined &&
      (activeRetryAction.status === 'mergeFailed' ||
        activeRetryAction.status === 'merging') &&
      isConfirmableHere(activeRetryAction)
    ) {
      return
    }
    if (activeRetryActionId !== null) {
      actionFeedback?.finishMergeRetryConfirmation(activeRetryActionId)
    }

    if (pendingAction === undefined) return
    const pullRequest = findPullRequestOnScreen(pendingAction)
    if (pullRequest === undefined) {
      // The request waits until a session that can confirm it is listed.
      if (!sessions.some(({ id }) => id === pendingAction.sessionId)) return
      if (!isConversationVisibleFor(pendingAction.sessionId, visibility)) {
        actionFeedback?.closeActivity()
        openSessionInInbox(pendingAction.sessionId)
        return
      }
    }
    // Kept, a request the screen cannot confirm would open the dialog later by
    // itself, or pull the user back on leaving.
    if (pullRequest === undefined || !isPullRequestMergeable(pullRequest)) {
      actionFeedback?.consumeMergeRetryConfirmation(pendingAction.id)
      actionFeedback?.finishMergeRetryConfirmation(pendingAction.id)
    }
  }, [
    actionFeedback,
    activeRetryAction,
    activeRetryActionId,
    findPullRequestOnScreen,
    isConfirmableHere,
    openSessionInInbox,
    pendingAction,
    sessions,
    visibility,
  ])

  useEffect(() => {
    if (
      pendingCommandOutputAction === undefined ||
      !sessions.some(
        (session) => session.id === pendingCommandOutputAction.sessionId,
      ) ||
      isConversationVisibleFor(pendingCommandOutputAction.sessionId, visibility)
    ) {
      return
    }

    actionFeedback?.closeActivity()
    openSessionInInbox(pendingCommandOutputAction.sessionId)
  }, [
    actionFeedback,
    openSessionInInbox,
    pendingCommandOutputAction,
    sessions,
    visibility,
  ])
}
