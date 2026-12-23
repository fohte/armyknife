import { useEffect, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import { reviewDocumentBodyForSession } from '#components/review-document-operation'
import { ReviewDocumentPanelContainer } from '#components/review-document-panel-container'
import {
  isNewIssueDraft,
  kindLabel,
  type ReviewDocumentSummariesState,
} from '#components/review-document-summary'
import { ReviewDraftSwitcher } from '#components/review-draft-switcher'
import { RunningTasksPanel } from '#components/running-tasks-panel'
import { getSessionPullRequests } from '#components/session-pull-request-utils'
import type { SessionStatusPanelTab } from '#components/session-status-panel'
import { SessionTasksPanel } from '#components/session-tasks-panel'
import { SessionTreePanel } from '#components/session-tree-panel'
import { useReviewDocumentLoader } from '#components/use-review-document-loader'
import { webUiLinkTargetUrl } from '#components/web-ui-link-target'
import { WebUiPane } from '#components/web-ui-pane'
import { webUiTabId } from '#components/web-ui-tab-id'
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
  reviewDocumentSummaries?: ReviewDocumentSummariesState | null
  onRetryReviewDocumentSummaries?: () => void
  backgroundTasks: readonly BackgroundTask[]
  sessionTree?: readonly SessionTreeNode[] | null
  sessionTreeError?: string | null
  sessionTreeViewState?: SessionTreeViewState | null
  onSessionTreeViewStateChange?: (state: SessionTreeViewState) => void
  onSelectSession?: (id: string) => void
  isMobile?: boolean
  statusPanelOpen?: boolean
  onCloseStatusPanel?: () => void
  hostname?: string
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
}

export function useConversationStatusPanel({
  session,
  sessionRefreshRevision = 0,
  backgroundTasks,
  sessionTree = null,
  sessionTreeError = null,
  sessionTreeViewState = null,
  onSessionTreeViewStateChange,
  onSelectSession = () => undefined,
  isMobile = false,
  statusPanelOpen = false,
  onCloseStatusPanel = () => undefined,
  hostname,
  onAction,
  reviewDocumentSummaries = null,
  onRetryReviewDocumentSummaries,
}: UseConversationStatusPanelOptions) {
  const { run } = useSessionOperations()
  const actionFeedback = useOptionalAsyncActionFeedback()
  const [activePanelTabId, setActivePanelTabId] = useState<string | null>(null)
  const [activeSessionTabId, setActiveSessionTabId] = useState('conversation')
  const [visitedSessionTabIds, setVisitedSessionTabIds] = useState(
    () => new Set(['conversation']),
  )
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
  const [isReviewFocusOpen, setReviewFocusOpen] = useState(false)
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
  ]
  const defaultPanelTabId = availableTabIds.includes('running')
    ? 'running'
    : (availableTabIds.find((id) => id !== 'pull-requests') ??
      availableTabIds[0] ??
      null)
  const activeTabId =
    activePanelTabId !== null && availableTabIds.includes(activePanelTabId)
      ? activePanelTabId
      : defaultPanelTabId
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
  const selectSessionTab = (id: string) => {
    if (!sessionTabIds.includes(id)) return
    setActiveSessionTabId(id)
    setVisitedSessionTabIds((current) =>
      current.has(id) ? current : new Set([...current, id]),
    )
  }
  useEffect(() => {
    if (selectedSessionTabId !== 'review-document' || isMobile) {
      setReviewFocusOpen(false)
    }
  }, [isMobile, selectedSessionTabId])
  const statusPanelTabs: readonly SessionStatusPanelTab[] = [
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
  ]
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
                          if (isMobile && statusPanelOpen) onCloseStatusPanel()
                        }}
                        onOpenFocus={() => {
                          if (!isMobile) setReviewFocusOpen(true)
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
    sessionTabs,
    sessionTabPanels,
    selectedSessionTabId,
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
    isReviewFocusOpen,
    reviewFocusBody: reviewDocumentBodyForSession(
      reviewDocumentState,
      session.id,
    ),
    onCloseReviewFocus: () => {
      setReviewFocusOpen(false)
    },
    onTabChange: setActivePanelTabId,
    tabs: statusPanelTabs,
  }
}
