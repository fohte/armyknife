import type { Dispatch, SetStateAction } from 'react'

import { type useOptionalAsyncActionFeedback } from '#async-action-feedback'
import {
  keepReviewDocumentEditsOnLatest,
  reviewDocumentPreviousEdits,
} from '#components/review-document-conflict-model'
import {
  frontmatterForReviewFinish,
  hasUnsavedReviewDocumentChanges,
  requestReviewDocumentAction,
  type ReviewDocumentState,
  type ReviewDocumentStates,
  updateReviewDocumentBody,
  updateReviewDocumentFrontmatter,
} from '#components/review-document-operation'
import { ReviewDocumentPanel } from '#components/review-document-panel'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { type useSessionOperations } from '#session-operation-context'
import type { ReviewDocumentAction } from '#session-operation-types'

type ReviewDocumentPanelContainerProps = {
  sessionId: string
  sessionTitle: string
  summary: ReviewDocumentSummary
  summaries: readonly ReviewDocumentSummary[]
  state: ReviewDocumentState
  setStates: Dispatch<SetStateAction<ReviewDocumentStates>>
  updateState: (
    update: (state: ReviewDocumentState) => ReviewDocumentState,
  ) => void
  invalidateReads: (documentId: string) => void
  refreshDocument: () => void
  run: ReturnType<typeof useSessionOperations>['run']
  feedback: ReturnType<typeof useOptionalAsyncActionFeedback>
  actionTimelineIndex?: number
  isMobile: boolean
  onSelectDocument: (id: string) => void
  onOpenConflict: () => void
  onOpenFocus: () => void
}

export function ReviewDocumentPanelContainer({
  sessionId,
  sessionTitle,
  summary,
  summaries,
  state,
  setStates,
  updateState,
  invalidateReads,
  refreshDocument,
  run,
  feedback,
  actionTimelineIndex,
  isMobile,
  onSelectDocument,
  onOpenConflict,
  onOpenFocus,
}: ReviewDocumentPanelContainerProps) {
  const document = state.document
  if (document === null) return null
  const openDraftConflict = () => {
    onSelectDocument(document.id)
    onOpenConflict()
    updateState((current) => ({ ...current, conflictView: 'compare' }))
  }
  const onAction = (action: 'save' | ReviewDocumentAction) => {
    requestReviewDocumentAction(
      sessionId,
      document,
      summary,
      action,
      setStates,
      run,
      sessionTitle,
      feedback,
      {
        timelineIndex: actionTimelineIndex,
        invalidateReads,
        refreshDocument,
        onOpenDraftConflict: openDraftConflict,
      },
    )
  }
  const conflict =
    state.conflictView === 'compare' || state.conflictView === 'reedit'
      ? state.conflictView
      : state.newerVersionAvailable
        ? 'band'
        : state.syncedAt !== null && state.syncedAt !== undefined
          ? 'synced'
          : 'none'

  return (
    <ReviewDocumentPanel
      summary={summary}
      summaries={summaries}
      isMobile={isMobile}
      canSave={summary.canSave}
      canFinish={summary.canFinish}
      relatedIssueTitles={document.relatedIssueTitles}
      baseDocument={state.loadedDocument}
      frontmatter={document.frontmatter}
      body={document.body}
      status={state.saveStatus}
      pendingAction={state.pendingAction}
      refreshError={state.refreshError}
      unsavedChanges={hasUnsavedReviewDocumentChanges(state)}
      newerVersionAvailable={state.newerVersionAvailable}
      conflict={conflict}
      latestDocument={state.latestDocument ?? null}
      conflictUpdatedAt={state.latestUpdatedAt ?? null}
      syncedAt={state.syncedAt ?? null}
      previousEdits={state.previousEdits ?? []}
      reeditLoadedAt={state.reeditLoadedAt ?? null}
      reeditBannerDismissed={state.reeditBannerDismissed ?? false}
      error={state.saveError}
      view={state.view}
      onSelectDocument={onSelectDocument}
      onCompare={() => {
        updateState((current) => ({ ...current, conflictView: 'compare' }))
      }}
      onBackToEditing={() => {
        updateState((current) => ({
          ...current,
          conflictView:
            (current.previousEdits?.length ?? 0) > 0 ? 'reedit' : 'none',
        }))
      }}
      onDismissReeditBanner={() => {
        updateState((current) => ({ ...current, reeditBannerDismissed: true }))
      }}
      onRetryLatest={refreshDocument}
      onKeepMyVersion={() => {
        const keptState = keepReviewDocumentEditsOnLatest(state)
        const keptDocument = keptState.document
        if (keptDocument === null) return
        setStates((current) => ({ ...current, [keptDocument.id]: keptState }))
        requestReviewDocumentAction(
          sessionId,
          keptDocument,
          summary,
          'save',
          setStates,
          run,
          sessionTitle,
          feedback,
          {
            invalidateReads,
            refreshDocument,
            onOpenDraftConflict: openDraftConflict,
          },
        )
      }}
      onUseLatestAndReedit={() => {
        updateState((current) => {
          if (
            current.document === null ||
            current.loadedDocument === null ||
            current.latestDocument == null
          ) {
            return current
          }
          return {
            ...current,
            document: current.latestDocument,
            loadedDocument: current.latestDocument,
            latestDocument: null,
            latestUpdatedAt: null,
            reeditLoadedAt: current.latestUpdatedAt ?? new Date().toISOString(),
            reeditBannerDismissed: false,
            prConflictPending: false,
            newerVersionAvailable: false,
            conflictView: 'reedit',
            previousEdits: [
              ...(current.previousEdits ?? []),
              ...reviewDocumentPreviousEdits(
                current.loadedDocument,
                current.document,
              ),
            ],
            syncedAt: null,
          }
        })
      }}
      onOpenFocus={onOpenFocus}
      onFrontmatterChange={(frontmatter) => {
        updateState((current) =>
          updateReviewDocumentFrontmatter(current, frontmatter),
        )
      }}
      onBodyChange={(body) => {
        updateState((current) => updateReviewDocumentBody(current, body))
      }}
      onViewChange={(view) => {
        updateState((current) => ({ ...current, view }))
      }}
      onSave={() => {
        onAction('save')
      }}
      onFinish={() => {
        requestReviewDocumentAction(
          sessionId,
          document,
          summary,
          'finish',
          setStates,
          run,
          sessionTitle,
          feedback,
          {
            frontmatter: frontmatterForReviewFinish(
              document.frontmatter,
              false,
              summary.kind === 'draft' &&
                summary.target.repository !== undefined,
            ),
            timelineIndex: actionTimelineIndex,
            invalidateReads,
            refreshDocument,
            onOpenDraftConflict: openDraftConflict,
            conflictActionLabel: 'Send back',
          },
        )
      }}
      onApproveForTranslation={() => {
        requestReviewDocumentAction(
          sessionId,
          document,
          summary,
          'finish',
          setStates,
          run,
          sessionTitle,
          feedback,
          {
            frontmatter: frontmatterForReviewFinish(document.frontmatter, true),
            timelineIndex: actionTimelineIndex,
            invalidateReads,
            refreshDocument,
            onOpenDraftConflict: openDraftConflict,
            conflictActionLabel: 'Approve for translation',
          },
        )
      }}
      onSubmit={(action) => {
        onAction(action)
      }}
    />
  )
}
