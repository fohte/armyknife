import { useCallback, useEffect, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import { useAgentUsageContext } from '#components/agent-usage-context'
import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import { ReviewDocumentPanelContainer } from '#components/review-document-panel-container'
import {
  isNewIssueDraft,
  kindLabel,
  type ReviewDocumentSummariesState,
} from '#components/review-document-summary'
import { ReviewDraftSwitcher } from '#components/review-draft-switcher'
import { SessionInfo } from '#components/session-info'
import { getSessionInfoDotGroups } from '#components/session-info-dot-groups'
import { SessionInfoSheetSummary } from '#components/session-info-sheet-summary'
import { getSessionPullRequests } from '#components/session-pull-request-utils'
import { SessionTreePanel } from '#components/session-tree-panel'
import { useReviewDocumentLoader } from '#components/use-review-document-loader'
import { webUiLinkTargetUrl } from '#components/web-ui-link-target'
import { WebUiPane } from '#components/web-ui-pane'
import { webUiTabId } from '#components/web-ui-tab-id'
import { useSessionOperations } from '#session-operation-context'
import { getSessionTasks } from '#session-task-utils'
import {
  defaultExpandedSessionIds,
  type SessionTreeViewState,
  visibleSessionTreeRows,
} from '#session-tree-model'
import type { BackgroundTask, Session, SessionTreeNode } from '#types'

type UseConversationPanelsOptions = {
  session: Session
  sessionRefreshRevision?: number
  reviewDocumentSummaries?: ReviewDocumentSummariesState | null
  onRetryReviewDocumentSummaries?: () => void
  backgroundTasks: readonly BackgroundTask[]
  sessionTree?: readonly SessionTreeNode[] | null
  sessionTreeError?: string | null
  sessionTreeViewState?: SessionTreeViewState | null
  onSessionTreeViewStateChange?: (state: SessionTreeViewState) => void
  onSelectSession?: (id: string) => void
  isMobile?: boolean
  sessionInfoOpen?: boolean
  onCloseSessionInfo?: () => void
  hostname?: string
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
}

export function useConversationPanels({
  session,
  sessionRefreshRevision = 0,
  backgroundTasks,
  sessionTree = null,
  sessionTreeError = null,
  sessionTreeViewState = null,
  onSessionTreeViewStateChange,
  onSelectSession = () => undefined,
  isMobile = false,
  sessionInfoOpen = false,
  onCloseSessionInfo = () => undefined,
  hostname,
  onAction,
  reviewDocumentSummaries = null,
  onRetryReviewDocumentSummaries,
}: UseConversationPanelsOptions) {
  const { run } = useSessionOperations()
  const actionFeedback = useOptionalAsyncActionFeedback()
  const { usage } = useAgentUsageContext()
  const [revealTasks, setRevealTasks] = useState(false)
  const onTasksRevealed = useCallback(() => {
    setRevealTasks(false)
  }, [])
  const [activeSessionTabId, setActiveSessionTabId] = useState('conversation')
  const [visitedSessionTabIds, setVisitedSessionTabIds] = useState(
    () => new Set(['conversation']),
  )
  const [fullScreenTabId, setFullScreenTabId] = useState<string | null>(null)
  const [webUiTargetOverrides, setWebUiTargetOverrides] = useState<
    Record<
      string,
      {
        url: string
        exposedUrl: string | null
        targetUrl: string | null
        navigationRequestId: number
      }
    >
  >({})
  const [pullRequestListTarget, setPullRequestListTarget] =
    useState<HTMLDivElement | null>(null)
  const [selectedReviewDocumentId, setSelectedReviewDocumentId] = useState<
    string | null
  >(null)
  const reviewDocuments =
    reviewDocumentSummaries?.status === 'ready'
      ? reviewDocumentSummaries.summaries
      : []
  const selectedSummary =
    reviewDocuments.find(
      (summary) => summary.id === selectedReviewDocumentId,
    ) ??
    reviewDocuments[0] ??
    null
  const selectedDocumentId = selectedSummary?.id ?? null
  const reviewTabCount = Math.max(
    session.reviewDocumentIds?.length ?? 0,
    reviewDocuments.length,
  )
  const pendingCritReviewUrl = getPendingCritReviewUrl(session)
  const registeredWebUis = (session.webUis ?? []).filter(
    (webUi) => webUi.name !== 'crit' || webUi.url.trim() !== '',
  )
  const webUis =
    pendingCritReviewUrl !== null &&
    !registeredWebUis.some((webUi) => webUi.name === 'crit')
      ? [...registeredWebUis, { name: 'crit', url: pendingCritReviewUrl }]
      : registeredWebUis
  const webUiTabIds = webUis.map(webUiTabId)
  const treeAvailable =
    session.hasSessionTree === true &&
    (sessionTreeError !== null ||
      sessionTree === null ||
      sessionTree.length > 1)
  const sessionTasks = getSessionTasks(session)
  const pullRequests = getSessionPullRequests(session)
  const {
    state: reviewDocumentState,
    setStates: setReviewDocumentStates,
    updateSelectedDocument: updateSelectedReviewDocument,
    invalidateReads: invalidateReviewDocumentReads,
    refresh: refreshSelectedReviewDocument,
    retry: retrySelectedReviewDocument,
  } = useReviewDocumentLoader({
    sessionId: session.id,
    sessionUpdatedAt: session.updatedAt,
    sessionRefreshRevision,
    selectedDocumentId,
    active: activeSessionTabId === 'review-document',
  })
  const draftTabLabel =
    reviewDocuments.length === 1
      ? reviewDocuments[0] === undefined
        ? 'Draft'
        : kindLabel(reviewDocuments[0])
      : reviewDocumentSummaries?.status === 'ready' &&
          reviewDocuments.length > 0 &&
          reviewDocuments.every(isNewIssueDraft)
        ? 'Issues'
        : reviewTabCount > 1
          ? 'Drafts'
          : 'Draft'
  const sessionTabs = [
    { id: 'conversation', label: 'Conversation' },
    ...webUis.map((webUi, index) => ({
      id: webUiTabIds[index] ?? `web-ui-${String(index)}`,
      label: webUi.name,
    })),
    ...(reviewTabCount === 0
      ? []
      : [
          {
            id: 'review-document',
            label: draftTabLabel,
            ...(reviewTabCount > 1 ? { count: reviewTabCount } : {}),
          },
        ]),
  ]
  const sessionTabIds = sessionTabs.map(({ id }) => id)
  const sessionTabIdsKey = sessionTabIds.join('\0')
  useEffect(() => {
    setVisitedSessionTabIds((current) => {
      const availableIds = new Set(sessionTabIdsKey.split('\0'))
      const next = new Set([...current].filter((id) => availableIds.has(id)))
      return next.size === current.size ? current : next
    })
  }, [sessionTabIdsKey])
  const selectedSessionTabId = sessionTabIds.includes(activeSessionTabId)
    ? activeSessionTabId
    : 'conversation'
  const isWebUiFullScreen = fullScreenTabId === selectedSessionTabId
  // Forget the full screen once its tab is left, so returning does not restore it.
  useEffect(() => {
    setFullScreenTabId((current) =>
      current === selectedSessionTabId ? current : null,
    )
  }, [selectedSessionTabId])
  const selectSessionTab = (id: string) => {
    if (!sessionTabIds.includes(id)) return
    setActiveSessionTabId(id)
    setVisitedSessionTabIds((current) =>
      current.has(id) ? current : new Set([...current, id]),
    )
  }
  const sessionTabPanels = [
    ...(reviewTabCount === 0
      ? []
      : [
          {
            id: 'review-document',
            content: (
              <div
                className="session-review-panel"
                data-size={isMobile ? 'phone' : 'desktop'}
              >
                <ReviewDraftSwitcher
                  summaries={reviewDocuments}
                  selectedId={selectedDocumentId}
                  onSelect={setSelectedReviewDocumentId}
                >
                  {selectedSummary === null ? (
                    reviewDocumentSummaries?.status === 'unavailable' ? (
                      <div className="session-tree-feedback" role="alert">
                        Could not load open drafts:{' '}
                        {reviewDocumentSummaries.error}
                        {onRetryReviewDocumentSummaries === undefined ? null : (
                          <button
                            type="button"
                            onClick={onRetryReviewDocumentSummaries}
                          >
                            Retry drafts
                          </button>
                        )}
                      </div>
                    ) : (
                      <div className="session-tree-feedback" role="status">
                        {reviewDocumentSummaries === null
                          ? 'Loading drafts…'
                          : 'No open drafts.'}
                      </div>
                    )
                  ) : reviewDocumentState === null ||
                    reviewDocumentState.sessionId !== session.id ||
                    (reviewDocumentState.loading &&
                      reviewDocumentState.document === null) ? (
                    <div className="session-tree-feedback" role="status">
                      Loading draft…
                    </div>
                  ) : reviewDocumentState.error !== null &&
                    reviewDocumentState.document === null ? (
                    <div className="session-tree-feedback" role="alert">
                      Could not load the draft: {reviewDocumentState.error}
                      <button
                        type="button"
                        onClick={retrySelectedReviewDocument}
                      >
                        Retry draft
                      </button>
                    </div>
                  ) : reviewDocumentState.document === null ? null : (
                    <ReferencesAsWritten value>
                      <ReviewDocumentPanelContainer
                        sessionId={session.id}
                        sessionTitle={session.title}
                        summary={selectedSummary}
                        state={reviewDocumentState}
                        setStates={setReviewDocumentStates}
                        updateState={updateSelectedReviewDocument}
                        invalidateReads={invalidateReviewDocumentReads}
                        refreshDocument={refreshSelectedReviewDocument}
                        run={run}
                        feedback={actionFeedback}
                        isMobile={isMobile}
                        onSelectDocument={setSelectedReviewDocumentId}
                        onOpenConflict={() => {
                          selectSessionTab('review-document')
                          if (isMobile && sessionInfoOpen) onCloseSessionInfo()
                        }}
                      />
                    </ReferencesAsWritten>
                  )}
                </ReviewDraftSwitcher>
              </div>
            ),
          },
        ]),
    ...webUis.map((webUi, index) => {
      const id = webUiTabIds[index] ?? `web-ui-${String(index)}`
      const targetOverride = webUiTargetOverrides[id]
      const overrideMatchesRegistration =
        targetOverride?.url === webUi.url &&
        targetOverride.exposedUrl === (webUi.exposedUrl ?? null)
      return {
        id,
        content: (
          <WebUiPane
            name={webUi.name}
            url={webUi.url}
            exposedUrl={webUi.exposedUrl ?? null}
            {...(hostname === undefined ? {} : { hostname })}
            {...(overrideMatchesRegistration
              ? {
                  targetUrlOverride: targetOverride.targetUrl,
                  navigationRequestId: targetOverride.navigationRequestId,
                }
              : {})}
            size={isMobile ? 'phone' : 'desktop'}
            isFullScreen={fullScreenTabId === id && isWebUiFullScreen}
            onToggleFullScreen={() => {
              setFullScreenTabId((current) => (current === id ? null : id))
            }}
          />
        ),
      }
    }),
  ]
  useEffect(() => {
    if (activeSessionTabId !== selectedSessionTabId) {
      setActiveSessionTabId(selectedSessionTabId)
    }
  }, [activeSessionTabId, selectedSessionTabId])
  const selectTreeSession = (id: string) => {
    if (isMobile) onCloseSessionInfo()
    onSelectSession(id)
  }
  const treeContent =
    sessionTree === null ? (
      sessionTreeError !== null ? (
        <div className="session-tree-feedback" role="alert">
          Could not load the session tree: {sessionTreeError}
        </div>
      ) : (
        <div className="session-tree-feedback" role="status">
          Loading session tree…
        </div>
      )
    ) : (
      <>
        {sessionTreeError === null ? null : (
          <div className="session-tree-feedback" role="alert">
            Could not refresh the session tree: {sessionTreeError}
          </div>
        )}
        <SessionTreePanel
          sessions={sessionTree}
          selectedSessionId={session.id}
          onSelectSession={selectTreeSession}
          size={isMobile ? 'phone' : 'desktop'}
          viewState={sessionTreeViewState}
          // A column shown by the pointer alone must leave the focus in place.
          restoreFocus={isMobile || sessionInfoOpen}
          {...(onSessionTreeViewStateChange === undefined
            ? {}
            : { onViewStateChange: onSessionTreeViewStateChange })}
        />
      </>
    )
  const treeSessions =
    !treeAvailable || sessionTree === null
      ? []
      : visibleSessionTreeRows(
          sessionTree,
          new Set(
            sessionTreeViewState?.expandedSessionIds ??
              defaultExpandedSessionIds(sessionTree, session.id),
          ),
        ).map((row) => row.session)
  const statusItems = (
    <SessionInfo
      // Keeps the opened row from carrying over to another session.
      key={session.id}
      isMobile={isMobile}
      sessionId={session.id}
      pullRequests={pullRequests}
      repo={session.repo}
      onPullRequestListTarget={setPullRequestListTarget}
      backgroundTasks={backgroundTasks}
      tasks={sessionTasks}
      primaryTaskId={session.task?.id ?? null}
      onMakePrimary={(taskId) => onAction('primary-task', { taskId })}
      tree={
        treeAvailable
          ? { count: sessionTree?.length ?? null, content: treeContent }
          : null
      }
      revealTasks={revealTasks}
      onTasksRevealed={onTasksRevealed}
    />
  )
  // The desktop column decides when to mount it. The phone mounts its sheet
  // while open, with what its header leaves out above the status items.
  const sessionInfo = !isMobile ? (
    statusItems
  ) : sessionInfoOpen ? (
    <>
      <SessionInfoSheetSummary
        session={session}
        usage={
          usage?.sessions.find((entry) => entry.sessionId === session.id) ??
          null
        }
        onSelectSession={selectTreeSession}
      />
      {statusItems}
    </>
  ) : null
  return {
    sessionInfo,
    sessionInfoDotGroups: getSessionInfoDotGroups({
      pullRequests,
      backgroundTasks,
      tasks: sessionTasks,
      treeSessions,
    }),
    onRevealTasks: () => {
      setRevealTasks(true)
    },
    pullRequestListTarget,
    onSelectDraft: setSelectedReviewDocumentId,
    sessionTabs,
    sessionTabPanels,
    selectedSessionTabId,
    isWebUiFullScreen,
    visitedSessionTabIds,
    selectSessionTab,
    onOpenCrit: () => {
      const critWebUi = webUis.find((webUi) => webUi.name === 'crit')
      if (critWebUi !== undefined) {
        selectSessionTab(webUiTabId(critWebUi))
      }
    },
    onOpenWebUi: (webUi: (typeof webUis)[number], url: string) => {
      const id = webUiTabId(webUi)
      const targetUrl = webUiLinkTargetUrl(webUi, url, hostname)
      setWebUiTargetOverrides((current) => ({
        ...current,
        [id]: {
          url: webUi.url,
          exposedUrl: webUi.exposedUrl ?? null,
          targetUrl,
          navigationRequestId: (current[id]?.navigationRequestId ?? 0) + 1,
        },
      }))
      selectSessionTab(id)
    },
  }
}
