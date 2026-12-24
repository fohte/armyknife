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
import { useReviewDocumentLabels } from '#components/use-review-document-labels'
import { type useSessionOperations } from '#session-operation-context'
import type { ReviewDocumentAction } from '#session-operation-types'

type ReviewDocumentPanelContainerProps = {
  sessionId: string
  sessionTitle: string
  summary: ReviewDocumentSummary
  state: ReviewDocumentState
  setStates: Dispatch<SetStateAction<ReviewDocumentStates>>
  updateState: (
    update: (state: ReviewDocumentState) => ReviewDocumentState,
  ) => void
  invalidateReads: (documentId: string) => void
  refreshDocument: () => void
  run: ReturnType<typeof useSessionOperations>['run']
  feedback: ReturnType<typeof useOptionalAsyncActionFeedback>
  isMobile: boolean
  onSelectDocument: (id: string) => void
  onOpenConflict: () => void
}

export function ReviewDocumentPanelContainer({
  sessionId,
  sessionTitle,
  summary,
  state,
  setStates,
  updateState,
  invalidateReads,
  refreshDocument,
  run,
  feedback,
  isMobile,
  onSelectDocument,
  onOpenConflict,
}: ReviewDocumentPanelContainerProps) {
  const document = state.document
  const labelSuggestions = useReviewDocumentLabels(
    document === null ? undefined : summary,
  )
  if (document === null) return null
  const openDraftConflict = () => {
    onSelectDocument(document.id)
    onOpenConflict()
    updateState((current) => ({ ...current, conflictView: 'compare' }))
  }
  const onAction = (
    action: 'save' | ReviewDocumentAction,
    discardUnresponsiveEditor = false,
  ) => {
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
        invalidateReads,
        refreshDocument,
        onOpenDraftConflict: openDraftConflict,
        discardUnresponsiveEditor,
      },
    )
  }
  const finishReview = (
    buttonLabel: string,
    discardUnresponsiveEditor = false,
  ) => {
    const forTranslation = buttonLabel === 'Approve for translation'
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
          forTranslation,
        ),
        invalidateReads,
        refreshDocument,
        onOpenDraftConflict: openDraftConflict,
        conflictActionLabel: forTranslation ? buttonLabel : 'Send back',
        buttonLabel,
        discardUnresponsiveEditor,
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
      isMobile={isMobile}
      canSave={summary.canSave}
      canFinish={summary.canFinish}
      relatedIssueTitles={document.relatedIssueTitles}
      labelSuggestions={labelSuggestions}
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
      refusedButtonLabel={state.refusedButtonLabel}
      view={state.view}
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
      onFinish={(buttonLabel) => {
        finishReview(buttonLabel)
      }}
      onApproveForTranslation={() => {
        finishReview('Approve for translation')
      }}
      onSubmit={(action) => {
        onAction(action)
      }}
      editorUnresponsive={state.unresponsiveAction !== undefined}
      onDiscardEditorInput={() => {
        const { unresponsiveAction, refusedButtonLabel } = state
        if (
          unresponsiveAction === undefined ||
          refusedButtonLabel === undefined
        ) {
          return
        }
        if (unresponsiveAction === 'finish') {
          finishReview(refusedButtonLabel, true)
        } else {
          onAction(unresponsiveAction, true)
        }
      }}
    />
  )
}
