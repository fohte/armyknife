import type { ComponentProps, ReactNode } from 'react'
import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react'

import { ConversationPane } from '#components/conversation-pane'
import { InboxEmptyPane } from '#components/inbox-empty-pane'
import { InboxItemPane } from '#components/inbox-item-pane'
import { InboxView } from '#components/inbox-view'
import { ResizableColumns } from '#components/resizable-columns'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import type { SessionTabReference } from '#components/session-view-tabs'
import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'
import type { SessionOperation } from '#session-operations'
import {
  defaultExpandedSessionIds,
  expandSessionAncestors,
  type SessionTreeViewState,
} from '#session-tree-model'
import type { Session, SessionTreeNode } from '#types'
import type { InboxItemPaneState } from '#use-inbox-item-pane'

type SessionTreeCacheEntry = {
  sessions: readonly SessionTreeNode[]
  refreshKey: number
  requestSequence: number
  refreshError: string | null
  viewState: SessionTreeViewState
}

function treeRefreshKey(
  treeSessionIds: ReadonlySet<string>,
  sessionRefreshRevisions: ReadonlyMap<string, number>,
  sessions: readonly Session[],
) {
  const treeRevision = [...treeSessionIds].reduce(
    (latestRevision, sessionId) =>
      Math.max(latestRevision, sessionRefreshRevisions.get(sessionId) ?? 0),
    0,
  )
  return sessions.reduce(
    (latestRevision, session) =>
      session.ancestorSessionIds.some((ancestorId) =>
        treeSessionIds.has(ancestorId),
      )
        ? Math.max(latestRevision, sessionRefreshRevisions.get(session.id) ?? 0)
        : latestRevision,
    treeRevision,
  )
}

function treeRefreshKeyForSelectedSession(
  selectedSession: Session | null | undefined,
  sessionRefreshRevisions: ReadonlyMap<string, number>,
  sessions: readonly Session[],
) {
  if (selectedSession == null) return 0

  const rootSessionId =
    selectedSession.ancestorSessionIds[0] ?? selectedSession.id

  return treeRefreshKey(
    new Set([rootSessionId]),
    sessionRefreshRevisions,
    sessions,
  )
}

function replaceTreeCacheEntry(
  current: ReadonlyMap<string, SessionTreeCacheEntry>,
  existing: SessionTreeCacheEntry,
  replacement: SessionTreeCacheEntry,
) {
  const next = new Map(current)
  for (const node of existing.sessions) {
    if (current.get(node.id) === existing) next.set(node.id, replacement)
  }
  return next
}

type InboxConversationPanesProps = {
  inboxProps: Omit<ComponentProps<typeof InboxView>, 'isMobile'>
  sessions?: readonly Session[]
  selectedSession: Session | null | undefined
  // What stands in place of the conversation on a desktop.
  itemPane?: InboxItemPaneState | null
  linkedMessageId?: string | null
  linkedMessageRequestId?: number
  onLinkedMessageConsumed?: () => void
  sessionRefreshRevisions: ReadonlyMap<string, number>
  isMobile: boolean
  showMobileConversation: boolean
  inboxHidden?: boolean
  sessionInfoOpen?: boolean
  onToggleSessionInfo?: () => void
  onCloseSessionInfo?: () => void
  sessionTabRequest?: SessionTabReference | null
  onSessionTabRequestHandled?: () => void
  onOpenSessionTab?: (sessionId: string, tabId: string) => void
  onOpenNavigation?: () => void
  mobileNavOpen?: boolean
  onBack: () => void
  onLater: (id: string) => void
  onCloseSession: (id: string, keepWorktree?: boolean) => void
  onRestartSession?: (
    sessionId: string,
    mode?: 'immediate' | 'whenIdle',
  ) => undefined | Promise<string | null>
  onOptimisticSessionOperation?: (operation: SessionOperation) => void
  onSelectSession: (id: string) => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  onOpenStarredSession?: (id: string) => void
  composerFocusRequest?: { sessionId: string; requestId: number } | null
  onComposerFocusRequestHandled?: (requestId: number) => void
  mobileUpdateNotice?: ReactNode
  newSessionPane?: ReactNode
  showMobileNewSession?: boolean
}

export function InboxConversationPanes({
  inboxProps,
  sessions = [],
  selectedSession,
  itemPane = null,
  linkedMessageId,
  linkedMessageRequestId = 0,
  onLinkedMessageConsumed,
  sessionRefreshRevisions,
  isMobile,
  showMobileConversation,
  inboxHidden = false,
  sessionInfoOpen = false,
  onToggleSessionInfo = () => undefined,
  onCloseSessionInfo = () => undefined,
  sessionTabRequest = null,
  onSessionTabRequestHandled,
  onOpenSessionTab,
  onOpenNavigation,
  mobileNavOpen = false,
  onBack,
  onLater,
  onCloseSession,
  onRestartSession,
  onOptimisticSessionOperation,
  onSelectSession,
  onSelectMessage,
  onOpenStarredSession,
  composerFocusRequest = null,
  onComposerFocusRequestHandled = () => undefined,
  mobileUpdateNotice,
  newSessionPane,
  showMobileNewSession = false,
}: InboxConversationPanesProps) {
  const sessionConversationCache = useSessionConversationCache()
  const linkedMessage = useMemo<LinkedConversationMessage | null>(
    () =>
      linkedMessageId == null || onLinkedMessageConsumed === undefined
        ? null
        : {
            id: linkedMessageId,
            onConsumed: onLinkedMessageConsumed,
            requestId: linkedMessageRequestId,
          },
    [linkedMessageId, linkedMessageRequestId, onLinkedMessageConsumed],
  )
  const [sessionTrees, setSessionTrees] = useState<
    ReadonlyMap<string, SessionTreeCacheEntry>
  >(() => new Map())
  const nextTreeRequestSequence = useRef(0)
  const pendingTreeRefreshes = useRef(
    new Map<string, { refreshKey: number; requestSequence: number }>(),
  )
  const sessionRefreshRevisionsRef = useRef(sessionRefreshRevisions)
  sessionRefreshRevisionsRef.current = sessionRefreshRevisions
  const sessionsRef = useRef(sessions)
  sessionsRef.current = sessions
  const previousSelectedSessionId = useRef(selectedSession?.id)
  const cacheSessionTree = useCallback(
    (
      tree: readonly SessionTreeNode[],
      selectedSessionId: string,
      requestRefreshKey: number,
      requestSequence: number,
    ) => {
      if (
        pendingTreeRefreshes.current.get(selectedSessionId)?.requestSequence ===
        requestSequence
      ) {
        pendingTreeRefreshes.current.delete(selectedSessionId)
      }
      const currentTreeRefreshKey = treeRefreshKey(
        new Set(tree.map((node) => node.id)),
        sessionRefreshRevisionsRef.current,
        sessionsRef.current,
      )
      const treeChangedWhileLoading = currentTreeRefreshKey > requestRefreshKey
      const cachedRefreshKey = treeChangedWhileLoading
        ? requestRefreshKey
        : currentTreeRefreshKey
      setSessionTrees((current) => {
        if (
          tree.some((node) => {
            const cached = current.get(node.id)
            return (
              cached !== undefined &&
              (cached.refreshKey > requestRefreshKey ||
                cached.requestSequence > requestSequence)
            )
          })
        ) {
          return current
        }
        const existing = current.get(selectedSessionId)
        const nodeIds = new Set(tree.map((node) => node.id))
        const viewState =
          existing === undefined
            ? {
                expandedSessionIds: [
                  ...defaultExpandedSessionIds(tree, selectedSessionId),
                ],
                focusedSessionId: selectedSessionId,
                treeHasFocus: false,
              }
            : {
                expandedSessionIds:
                  existing.viewState.expandedSessionIds.filter((id) =>
                    nodeIds.has(id),
                  ),
                focusedSessionId: nodeIds.has(
                  existing.viewState.focusedSessionId,
                )
                  ? existing.viewState.focusedSessionId
                  : selectedSessionId,
                treeHasFocus: existing.viewState.treeHasFocus,
              }
        const entry: SessionTreeCacheEntry = {
          sessions: tree,
          refreshKey: cachedRefreshKey,
          requestSequence,
          refreshError: null,
          viewState,
        }
        const next = new Map(current)
        if (existing !== undefined) {
          for (const node of existing.sessions) {
            if (current.get(node.id) === existing) next.delete(node.id)
          }
        }
        for (const node of tree) next.set(node.id, entry)
        return next
      })
    },
    [],
  )
  const markTreeRefreshStarted = useCallback(
    (selectedSessionId: string, requestRefreshKey: number) => {
      const requestSequence = nextTreeRequestSequence.current + 1
      nextTreeRequestSequence.current = requestSequence
      pendingTreeRefreshes.current.set(selectedSessionId, {
        refreshKey: requestRefreshKey,
        requestSequence,
      })
      setSessionTrees((current) => {
        const existing = current.get(selectedSessionId)
        if (
          existing !== undefined &&
          existing.refreshKey <= requestRefreshKey
        ) {
          const replacement = {
            ...existing,
            refreshKey: requestRefreshKey,
            requestSequence,
            refreshError: null,
          }
          return replaceTreeCacheEntry(current, existing, replacement)
        }
        return current
      })
      return requestSequence
    },
    [],
  )
  const recordTreeRefreshFailure = useCallback(
    (
      selectedSessionId: string,
      requestRefreshKey: number,
      requestSequence: number,
      message: string,
    ) => {
      if (
        pendingTreeRefreshes.current.get(selectedSessionId)?.requestSequence ===
        requestSequence
      ) {
        pendingTreeRefreshes.current.delete(selectedSessionId)
      }
      setSessionTrees((current) => {
        const existing = current.get(selectedSessionId)
        if (
          existing === undefined ||
          existing.refreshKey > requestRefreshKey ||
          existing.requestSequence > requestSequence
        ) {
          return current
        }
        const entry = {
          ...existing,
          refreshKey: requestRefreshKey,
          requestSequence,
          refreshError: message,
        }
        return replaceTreeCacheEntry(current, existing, entry)
      })
    },
    [],
  )
  const updateTreeViewState = useCallback(
    (selectedSessionId: string, viewState: SessionTreeViewState) => {
      setSessionTrees((current) => {
        const existing = current.get(selectedSessionId)
        if (existing === undefined) return current
        const entry = { ...existing, viewState }
        return replaceTreeCacheEntry(current, existing, entry)
      })
    },
    [],
  )
  const inboxView = (
    <InboxView
      {...inboxProps}
      isMobile={isMobile}
      mobileUpdateNotice={isMobile ? mobileUpdateNotice : undefined}
    />
  )
  const selectedTreeCache =
    selectedSession == null ? undefined : sessionTrees.get(selectedSession.id)
  const selectedTreeRefreshKey =
    selectedTreeCache === undefined
      ? (pendingTreeRefreshes.current.get(selectedSession?.id ?? '')
          ?.refreshKey ??
        treeRefreshKeyForSelectedSession(
          selectedSession,
          sessionRefreshRevisions,
          sessions,
        ))
      : treeRefreshKey(
          new Set(selectedTreeCache.sessions.map((node) => node.id)),
          sessionRefreshRevisions,
          sessions,
        )
  const skipSessionTreeFetch =
    selectedTreeCache !== undefined &&
    selectedTreeCache.refreshKey === selectedTreeRefreshKey
  useLayoutEffect(() => {
    const selectedSessionId = selectedSession?.id
    if (previousSelectedSessionId.current === selectedSessionId) return
    previousSelectedSessionId.current = selectedSessionId
    if (selectedSessionId === undefined) return
    setSessionTrees((current) => {
      const existing = current.get(selectedSessionId)
      if (existing === undefined) return current
      const viewState = expandSessionAncestors(
        existing.sessions,
        selectedSessionId,
        existing.viewState,
      )
      if (viewState === existing.viewState) return current
      return replaceTreeCacheEntry(current, existing, {
        ...existing,
        viewState,
      })
    })
  }, [selectedSession?.id])
  const contentRef = useRef<HTMLDivElement>(null)
  const itemTitleRef = useRef<HTMLHeadingElement>(null)
  // Read while rendering, before the commit removes the previous item's content.
  const focusWasInPane =
    contentRef.current?.contains(document.activeElement) === true
  useLayoutEffect(() => {
    if (itemPane?.type === 'item' && itemPane.advanced && focusWasInPane) {
      itemTitleRef.current?.focus()
    }
  })
  const closeSession = (sessionId: string) => {
    sessionConversationCache?.clearCachedConversation(sessionId)
    onCloseSession(sessionId)
  }
  const composerFocusRequestIdFor = (sessionId: string) =>
    composerFocusRequest?.sessionId === sessionId
      ? composerFocusRequest.requestId
      : null
  let besidePane: ReactNode = null
  if (itemPane?.type === 'empty') {
    besidePane = (
      <InboxEmptyPane
        sessions={sessions}
        onSelectSession={onOpenStarredSession ?? onSelectSession}
      />
    )
  } else if (itemPane?.type === 'item') {
    const { id } = itemPane.item.session
    besidePane = (
      <InboxItemPane
        // Items of one session share its conversation and its reply box.
        key={id}
        item={itemPane.item}
        sessions={sessions}
        position={itemPane.position}
        onPrevious={itemPane.onPrevious}
        onNext={itemPane.onNext}
        refreshKey={sessionRefreshRevisions.get(id) ?? 0}
        titleRef={itemTitleRef}
        composerFocusRequestId={composerFocusRequestIdFor(id)}
        onComposerFocusRequestHandled={onComposerFocusRequestHandled}
        onOpenSessionTab={(sessionId, tabId) => {
          onOpenSessionTab?.(sessionId, tabId)
        }}
        onSelectSession={onSelectSession}
        {...(onSelectMessage === undefined ? {} : { onSelectMessage })}
        onClose={() => {
          closeSession(id)
        }}
        {...(onOptimisticSessionOperation === undefined
          ? {}
          : { onOptimisticSessionOperation })}
      />
    )
  }
  const conversationPane =
    newSessionPane ??
    besidePane ??
    (selectedSession != null && (!isMobile || showMobileConversation) ? (
      <ConversationPane
        key={selectedSession.id}
        session={selectedSession}
        linkedMessage={linkedMessage}
        sessions={sessions}
        initialSessionTree={selectedTreeCache?.sessions ?? null}
        initialSessionTreeError={selectedTreeCache?.refreshError ?? null}
        initialSessionTreeViewState={selectedTreeCache?.viewState ?? null}
        shouldSkipSessionTreeFetch={skipSessionTreeFetch}
        sessionTreeRefreshKey={selectedTreeRefreshKey}
        onSessionTreeLoaded={cacheSessionTree}
        onSessionTreeRequestStarted={markTreeRefreshStarted}
        onSessionTreeRequestFailed={recordTreeRefreshFailure}
        onSessionTreeViewStateChange={updateTreeViewState}
        refreshKey={sessionRefreshRevisions.get(selectedSession.id) ?? 0}
        isMobile={isMobile}
        mobileUpdateNotice={isMobile ? mobileUpdateNotice : undefined}
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={onToggleSessionInfo}
        onCloseSessionInfo={onCloseSessionInfo}
        sessionTabRequest={sessionTabRequest}
        {...(onSessionTabRequestHandled === undefined
          ? {}
          : { onSessionTabRequestHandled })}
        {...(onOpenSessionTab === undefined ? {} : { onOpenSessionTab })}
        {...(onOpenNavigation === undefined ? {} : { onOpenNavigation })}
        mobileNavOpen={mobileNavOpen}
        {...(onOptimisticSessionOperation === undefined
          ? {}
          : { onOptimisticSessionOperation })}
        onBack={onBack}
        {...(onSelectMessage === undefined ? {} : { onSelectMessage })}
        onLater={() => {
          onLater(selectedSession.id)
        }}
        {...(onRestartSession === undefined ? {} : { onRestartSession })}
        onClose={() => {
          closeSession(selectedSession.id)
        }}
        isToday={selectedSession.isToday === true}
        composerFocusRequestId={composerFocusRequestIdFor(selectedSession.id)}
        onComposerFocusRequestHandled={onComposerFocusRequestHandled}
        onToggleToday={(isToday) => {
          inboxProps.onToggleToday(selectedSession.id, isToday)
        }}
        onSelectSession={onSelectSession}
      />
    ) : null)

  if (isMobile) {
    return (
      <>
        {inboxView}
        {showMobileNewSession ? newSessionPane : conversationPane}
      </>
    )
  }

  return (
    <ResizableColumns
      first={inboxHidden ? null : inboxView}
      second={
        // Beside the list, nothing to show means no pane and no separator.
        !inboxHidden && conversationPane === null ? null : (
          // Always wrapped, so an appearing error does not remount the pane.
          <div className="inbox-conversation-content" ref={contentRef}>
            {inboxHidden && inboxProps.error !== null ? (
              <p className="load-message is-error" role="status">
                {inboxProps.error}
              </p>
            ) : null}
            {conversationPane}
          </div>
        )
      }
      storageKey="agent-watch:inbox-width"
      firstSize={460}
      firstMinSize={200}
      secondMinSize={300}
      label="Resize session list and conversation"
      fillFirstPaneWhenAlone={false}
    />
  )
}
