import { useEffect, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import {
  frontmatterForReviewFinish,
  hasUnsavedReviewDocumentChanges,
  requestReviewDocumentAction,
  reviewDocumentBodyForSession,
} from '#components/review-document-operation'
import { ReviewDocumentPanel } from '#components/review-document-panel'
import type { ReviewDocumentSummariesState } from '#components/review-document-summary'
import { RunningTasksPanel } from '#components/running-tasks-panel'
import { getSessionPullRequests } from '#components/session-pull-request-utils'
import type { SessionStatusPanelTab } from '#components/session-status-panel'
import { SessionTasksPanel } from '#components/session-tasks-panel'
import { SessionTreePanel } from '#components/session-tree-panel'
import { useReviewDocumentLoader } from '#components/use-review-document-loader'
import { useWebUiFullscreen } from '#components/use-web-ui-fullscreen'
import { WebUiPane } from '#components/web-ui-pane'
import { webUiTabId } from '#components/web-ui-tab-id'
import { webUiTargetUrl } from '#components/web-ui-target-url'
import { useSessionOperations } from '#session-operation-context'
import { getSessionTasks } from '#session-task-utils'
import {
  needsActionDescendantCount,
  type SessionTreeViewState,
} from '#session-tree-model'
import type { BackgroundTask, Session, SessionTreeNode } from '#types'

type UseConversationStatusPanelOptions = {
  session: Session
  sessionRefreshRevision?: number
  actionTimelineIndex?: number | undefined
  reviewDocumentSummaries?: ReviewDocumentSummariesState | null
  onRetryReviewDocumentSummaries?: () => void
  backgroundTasks: readonly BackgroundTask[]
  sessionTree?: readonly SessionTreeNode[] | null
  sessionTreeError?: string | null
  sessionTreeViewState?: SessionTreeViewState | null
  onSessionTreeViewStateChange?: (state: SessionTreeViewState) => void
  onSelectSession?: (id: string) => void
  statusPanelOpen?: boolean
  isMobile?: boolean
  hostname?: string
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
  onCloseStatusPanel: () => void
}

export function useConversationStatusPanel({
  session,
  sessionRefreshRevision = 0,
  actionTimelineIndex,
  backgroundTasks,
  sessionTree = null,
  sessionTreeError = null,
  sessionTreeViewState = null,
  onSessionTreeViewStateChange,
  onSelectSession = () => undefined,
  statusPanelOpen = false,
  isMobile = false,
  hostname,
  onAction,
  onCloseStatusPanel,
  reviewDocumentSummaries = null,
  onRetryReviewDocumentSummaries,
}: UseConversationStatusPanelOptions) {
  const { run } = useSessionOperations()
  const actionFeedback = useOptionalAsyncActionFeedback()
  const [activePanelTabId, setActivePanelTabId] = useState<string | null>(null)
  const [pullRequestListTarget, setPullRequestListTarget] =
    useState<HTMLDivElement | null>(null)
  const [selectedReviewDocumentId, setSelectedReviewDocumentId] = useState<
    string | null
  >(null)
  const [isReviewFocusOpen, setReviewFocusOpen] = useState(false)
  const reviewDocumentId = session.reviewDocumentId
  const reviewDocuments =
    reviewDocumentSummaries?.status === 'ready'
      ? reviewDocumentSummaries.summaries
      : []
  const selectedSummary =
    reviewDocuments.find(
      (summary) => summary.id === selectedReviewDocumentId,
    ) ??
    reviewDocuments.find((summary) => summary.id === reviewDocumentId) ??
    reviewDocuments[0] ??
    null
  const selectedDocumentId = selectedSummary?.id ?? null
  const reviewTabCount = Math.max(
    session.reviewDocumentCount ?? Number(reviewDocumentId != null),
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
  const {
    request: fullscreenRequest,
    webUiRequest: fullscreenWebUi,
    mobileWebUi,
    openWebUi: onOpenWebUiInFullscreen,
    closeWebUi: closeFullscreenWebUi,
  } = useWebUiFullscreen({
    isMobile,
    statusPanelOpen,
    ...(hostname === undefined ? {} : { hostname }),
    onSelectTab: setActivePanelTabId,
    onClose: onCloseStatusPanel,
  })
  const treeCount =
    sessionTree === null
      ? 0
      : needsActionDescendantCount(sessionTree, session.id)
  const treeAvailable =
    session.hasSessionTree === true &&
    (sessionTreeError !== null ||
      sessionTree === null ||
      sessionTree.length > 1)
  const sessionTasks = getSessionTasks(session)
  const pullRequests = getSessionPullRequests(session)
  const availableTabIds = [
    ...(backgroundTasks.length === 0 ? [] : ['running']),
    ...(isMobile && pullRequests.length > 0 ? ['pull-requests'] : []),
    ...(sessionTasks.length === 0 ? [] : ['tasks']),
    ...(treeAvailable ? ['tree'] : []),
    ...(reviewTabCount === 0 ? [] : ['review-document']),
    ...webUiTabIds,
  ]
  const defaultPanelTabId =
    [...[...webUiTabIds].reverse(), 'review-document', 'running'].find((id) =>
      availableTabIds.includes(id),
    ) ??
    availableTabIds.find((id) => id !== 'pull-requests') ??
    availableTabIds[0] ??
    null
  const activeTabId =
    activePanelTabId !== null && availableTabIds.includes(activePanelTabId)
      ? activePanelTabId
      : defaultPanelTabId
  const {
    state: reviewDocumentState,
    setStates: setReviewDocumentStates,
    updateSelectedDocument: updateSelectedReviewDocument,
    preservePendingReads: preservePendingReviewDocumentReads,
    invalidateReads: invalidateReviewDocumentReads,
    retry: retrySelectedReviewDocument,
  } = useReviewDocumentLoader({
    sessionId: session.id,
    sessionUpdatedAt: session.updatedAt,
    sessionRefreshRevision,
    selectedDocumentId,
    active: statusPanelOpen && activeTabId === 'review-document',
  })
  useEffect(() => {
    if (!statusPanelOpen || isMobile) setReviewFocusOpen(false)
  }, [isMobile, statusPanelOpen])
  const tabs: readonly SessionStatusPanelTab[] = [
    ...(availableTabIds.includes('running')
      ? [
          {
            id: 'running',
            label: 'Running',
            count: backgroundTasks.length,
            content: (
              <RunningTasksPanel
                sessionId={session.id}
                tasks={backgroundTasks}
              />
            ),
          },
        ]
      : []),
    ...(availableTabIds.includes('pull-requests')
      ? [
          {
            id: 'pull-requests',
            label: 'PRs',
            count: pullRequests.length,
            showCount: true,
            content: <div ref={setPullRequestListTarget} />,
          },
        ]
      : []),
    ...(availableTabIds.includes('tasks')
      ? [
          {
            id: 'tasks',
            label: 'Tasks',
            count: sessionTasks.length,
            showCount: true,
            content: (
              <SessionTasksPanel
                tasks={sessionTasks}
                repo={session.repo}
                primaryTaskId={session.task?.id ?? null}
                onMakePrimary={(taskId) => onAction('primary-task', { taskId })}
              />
            ),
          },
        ]
      : []),
    ...(availableTabIds.includes('tree')
      ? [
          {
            id: 'tree',
            label: 'Tree',
            count: treeCount,
            visible: true,
            showCount: treeCount > 0,
            countTone: 'warning' as const,
            content:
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
                    onSelectSession={onSelectSession}
                    size={isMobile ? 'phone' : 'desktop'}
                    viewState={sessionTreeViewState}
                    {...(onSessionTreeViewStateChange === undefined
                      ? {}
                      : { onViewStateChange: onSessionTreeViewStateChange })}
                  />
                </>
              ),
          },
        ]
      : []),
    ...(availableTabIds.includes('review-document')
      ? [
          {
            id: 'review-document',
            label: 'Review',
            count: reviewTabCount,
            visible: true,
            showCount: true,
            content:
              selectedSummary === null ? (
                reviewDocumentSummaries?.status === 'unavailable' ? (
                  <div className="session-tree-feedback" role="alert">
                    Could not load open drafts: {reviewDocumentSummaries.error}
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
                  <button type="button" onClick={retrySelectedReviewDocument}>
                    Retry draft
                  </button>
                </div>
              ) : reviewDocumentState.document === null ? null : (
                <ReviewDocumentPanel
                  summary={selectedSummary}
                  summaries={reviewDocuments}
                  isMobile={isMobile}
                  canSave={selectedSummary.canSave}
                  canFinish={selectedSummary.canFinish}
                  relatedIssueTitles={
                    reviewDocumentState.document.relatedIssueTitles
                  }
                  frontmatter={reviewDocumentState.document.frontmatter}
                  body={reviewDocumentState.document.body}
                  status={reviewDocumentState.saveStatus}
                  pendingAction={reviewDocumentState.pendingAction}
                  refreshError={reviewDocumentState.refreshError}
                  unsavedChanges={hasUnsavedReviewDocumentChanges(
                    reviewDocumentState,
                  )}
                  newerVersionAvailable={
                    reviewDocumentState.newerVersionAvailable
                  }
                  error={reviewDocumentState.saveError}
                  view={reviewDocumentState.view}
                  onSelectDocument={setSelectedReviewDocumentId}
                  onOpenFocus={() => {
                    if (!isMobile) setReviewFocusOpen(true)
                  }}
                  onFrontmatterChange={(frontmatter) => {
                    updateSelectedReviewDocument((current) => ({
                      ...current,
                      document:
                        current.document === null
                          ? null
                          : { ...current.document, frontmatter },
                      saveStatus: 'idle',
                      saveError: null,
                    }))
                  }}
                  onBodyChange={(body) => {
                    updateSelectedReviewDocument((current) => ({
                      ...current,
                      document:
                        current.document === null
                          ? null
                          : { ...current.document, body },
                      saveStatus: 'idle',
                      saveError: null,
                    }))
                  }}
                  onViewChange={(view) => {
                    updateSelectedReviewDocument((current) => ({
                      ...current,
                      view,
                    }))
                  }}
                  onSave={() => {
                    const document = reviewDocumentState.document
                    if (document !== null)
                      requestReviewDocumentAction(
                        session.id,
                        document,
                        selectedSummary,
                        'save',
                        setReviewDocumentStates,
                        run,
                        session.title,
                        actionFeedback,
                        {
                          timelineIndex: actionTimelineIndex,
                          preservePendingReads:
                            preservePendingReviewDocumentReads,
                          invalidateReads: invalidateReviewDocumentReads,
                        },
                      )
                  }}
                  onFinish={() => {
                    const document = reviewDocumentState.document
                    if (document !== null)
                      requestReviewDocumentAction(
                        session.id,
                        document,
                        selectedSummary,
                        'finish',
                        setReviewDocumentStates,
                        run,
                        session.title,
                        actionFeedback,
                        {
                          frontmatter: frontmatterForReviewFinish(
                            document.frontmatter,
                            false,
                            selectedSummary.kind === 'draft' &&
                              selectedSummary.target.repository !== undefined,
                          ),
                          timelineIndex: actionTimelineIndex,
                          preservePendingReads:
                            preservePendingReviewDocumentReads,
                          invalidateReads: invalidateReviewDocumentReads,
                        },
                      )
                  }}
                  onApproveForTranslation={() => {
                    const document = reviewDocumentState.document
                    if (document !== null)
                      requestReviewDocumentAction(
                        session.id,
                        document,
                        selectedSummary,
                        'finish',
                        setReviewDocumentStates,
                        run,
                        session.title,
                        actionFeedback,
                        {
                          frontmatter: frontmatterForReviewFinish(
                            document.frontmatter,
                            true,
                          ),
                          timelineIndex: actionTimelineIndex,
                          preservePendingReads:
                            preservePendingReviewDocumentReads,
                          invalidateReads: invalidateReviewDocumentReads,
                        },
                      )
                  }}
                  onSubmit={(action) => {
                    const document = reviewDocumentState.document
                    if (document !== null)
                      requestReviewDocumentAction(
                        session.id,
                        document,
                        selectedSummary,
                        action,
                        setReviewDocumentStates,
                        run,
                        session.title,
                        actionFeedback,
                        {
                          timelineIndex: actionTimelineIndex,
                          preservePendingReads:
                            preservePendingReviewDocumentReads,
                          invalidateReads: invalidateReviewDocumentReads,
                        },
                      )
                  }}
                />
              ),
          },
        ]
      : []),
    ...webUis.map((webUi, index) => ({
      id: webUiTabIds[index] ?? `web-ui-${String(index)}`,
      label: webUi.name,
      count: 1,
      content: (
        <WebUiPane
          name={webUi.name}
          url={
            fullscreenWebUi?.webUi.name === webUi.name
              ? fullscreenWebUi.url
              : webUi.url
          }
          {...(fullscreenWebUi?.webUi.name === webUi.name
            ? { targetUrlOverride: fullscreenWebUi.targetUrl }
            : {})}
          exposedUrl={webUi.exposedUrl ?? null}
          size={isMobile ? 'phone' : 'desktop'}
          fullscreenRequest={
            fullscreenWebUi?.webUi.name === webUi.name ? fullscreenRequest : 0
          }
          onClose={closeFullscreenWebUi}
        />
      ),
    })),
  ]
  useEffect(() => {
    if (
      activePanelTabId !== activeTabId &&
      (activePanelTabId !== null || activeTabId !== 'pull-requests')
    ) {
      setActivePanelTabId(activeTabId === 'pull-requests' ? null : activeTabId)
    }
  }, [activePanelTabId, activeTabId])
  return {
    activeTabId,
    pullRequestListTarget,
    onOpenCritInFullscreen: () => {
      const critWebUi = webUis.find((webUi) => webUi.name === 'crit')
      if (critWebUi !== undefined) {
        onOpenWebUiInFullscreen(
          critWebUi,
          critWebUi.url,
          webUiTargetUrl(critWebUi, hostname),
        )
      }
    },
    onOpenWebUiInFullscreen,
    fullscreenWebUi,
    mobileWebUi,
    isReviewFocusOpen,
    reviewFocusBody: reviewDocumentBodyForSession(
      reviewDocumentState,
      session.id,
    ),
    onCloseReviewFocus: () => {
      setReviewFocusOpen(false)
    },
    onTabChange: setActivePanelTabId,
    tabs,
  }
}
