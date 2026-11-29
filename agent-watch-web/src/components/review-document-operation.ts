import type { Dispatch, SetStateAction } from 'react'

import {
  type AsyncActionOutcome,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { type ReviewDocumentResponse } from '#components/conversation-pane-response'
import { reviewDocumentActionLabel } from '#components/review-document-action-label'
import type { ReviewDocumentPreviousEdit } from '#components/review-document-conflict-model'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { useSessionOperations } from '#session-operation-context'
import type {
  ExpectedPullRequestTarget,
  ReviewDocumentAction,
} from '#session-operation-types'
import { createSessionOperation } from '#session-operations'
import type { JsonValue } from '#types'

export type ReviewDocumentState = {
  sessionId: string
  reviewDocumentId: string
  document: ReviewDocumentResponse | null
  loadedDocument: ReviewDocumentResponse | null
  error: string | null
  loading: boolean
  refreshError: string | null
  refreshAfterAction: boolean
  saveStatus: 'idle' | 'saving' | 'saved' | 'error' | 'finishing' | 'submitting'
  saveError: string | null
  pendingAction?: ReviewDocumentAction | undefined
  newerVersionAvailable: boolean
  latestDocument?: ReviewDocumentResponse | null
  latestUpdatedAt?: string | null
  prConflictPending?: boolean
  syncedAt?: string | null
  conflictView?: 'none' | 'compare' | 'reedit'
  previousEdits?: readonly ReviewDocumentPreviousEdit[]
  view: 'edit' | 'preview'
}

export type ReviewDocumentStates = Record<string, ReviewDocumentState>

export function updateReviewDocumentFrontmatter(
  state: ReviewDocumentState,
  frontmatter: JsonValue,
): ReviewDocumentState {
  if (
    state.document === null ||
    JSON.stringify(state.document.frontmatter) === JSON.stringify(frontmatter)
  ) {
    return state
  }
  return {
    ...state,
    document: { ...state.document, frontmatter },
    syncedAt: null,
    saveStatus: 'idle',
    saveError: null,
  }
}

export function updateReviewDocumentBody(
  state: ReviewDocumentState,
  body: string,
): ReviewDocumentState {
  if (state.document === null || state.document.body === body) return state
  return {
    ...state,
    document: { ...state.document, body },
    syncedAt: null,
    saveStatus: 'idle',
    saveError: null,
  }
}

export function hasUnsavedReviewDocumentChanges(
  state: Pick<ReviewDocumentState, 'document' | 'loadedDocument'>,
) {
  if (state.document === null || state.loadedDocument === null) return false
  return (
    state.document.body !== state.loadedDocument.body ||
    JSON.stringify(state.document.frontmatter) !==
      JSON.stringify(state.loadedDocument.frontmatter)
  )
}

export function reviewDocumentBodyForSession(
  state: ReviewDocumentState | null,
  sessionId: string,
) {
  if (
    state === null ||
    state.sessionId !== sessionId ||
    state.error !== null ||
    state.document === null
  ) {
    return null
  }
  return state.document.body
}

export function requestReviewDocumentAction(
  sessionId: string,
  document: ReviewDocumentResponse,
  summary: ReviewDocumentSummary,
  action: 'save' | 'finish' | ReviewDocumentAction,
  setState: Dispatch<SetStateAction<ReviewDocumentStates>>,
  run: ReturnType<typeof useSessionOperations>['run'],
  sessionTitle: string,
  feedback: ReturnType<typeof useOptionalAsyncActionFeedback>,
  {
    frontmatter = document.frontmatter,
    timelineIndex,
    invalidateReads,
    refreshDocument,
    onOpenDraftConflict,
  }: {
    frontmatter?: JsonValue
    timelineIndex?: number | undefined
    invalidateReads?: ((documentId: string) => void) | undefined
    refreshDocument?: (() => void) | undefined
    onOpenDraftConflict?: (() => void) | undefined
  } = {},
) {
  const savedRevision = (value: unknown) =>
    typeof value === 'object' &&
    value !== null &&
    'revision' in value &&
    typeof value.revision === 'string'
      ? value.revision
      : null
  setState((current) => {
    const state = current[document.id]
    if (state === undefined || state.sessionId !== sessionId) return current
    return {
      ...current,
      [document.id]: {
        ...state,
        saveStatus:
          action === 'save'
            ? 'saving'
            : action === 'finish'
              ? 'finishing'
              : 'submitting',
        saveError: null,
        ...(action === 'save' || action === 'finish'
          ? { pendingAction: undefined }
          : { pendingAction: action }),
      },
    }
  })

  const onSuccess = (result: unknown) => {
    const revision = savedRevision(result)
    const nextRevision = revision ?? document.revision
    invalidateReads?.(document.id)
    setState((current) => {
      const state = current[document.id]
      if (state === undefined || state.sessionId !== sessionId) return current
      return {
        ...current,
        [document.id]: {
          ...state,
          ...(state.document === null
            ? {}
            : {
                document: {
                  ...state.document,
                  frontmatter,
                  revision: nextRevision,
                },
                loadedDocument: {
                  ...document,
                  frontmatter,
                  revision: nextRevision,
                },
              }),
          saveStatus: 'saved',
          saveError: null,
          newerVersionAvailable: false,
          prConflictPending: false,
        },
      }
    })
  }
  const onError = (error: Error) => {
    const isCreatePrConflict =
      action === 'create_pr' &&
      'code' in error &&
      error.code === 'review_document_changed'
    setState((current) => {
      const state = current[document.id]
      return state === undefined || state.sessionId !== sessionId
        ? current
        : {
            ...current,
            [document.id]: {
              ...state,
              ...('revision' in error &&
              typeof error.revision === 'string' &&
              state.document !== null
                ? {
                    document: {
                      ...state.document,
                      revision: error.revision,
                    },
                  }
                : {}),
              saveStatus: isCreatePrConflict ? 'idle' : 'error',
              saveError: isCreatePrConflict ? null : error.message,
              ...(isCreatePrConflict
                ? {
                    newerVersionAvailable: true,
                    latestUpdatedAt: new Date().toISOString(),
                    prConflictPending: true,
                    conflictView: 'none' as const,
                  }
                : {}),
              pendingAction: undefined,
            },
          }
    })
    if (isCreatePrConflict) {
      invalidateReads?.(document.id)
      refreshDocument?.()
    }
  }
  const operationName =
    action === 'save' || action === 'finish' ? action : 'action'
  const operation = createSessionOperation(
    sessionId,
    `review-document/${operationName}`,
    {
      id: document.id,
      revision: document.revision,
      frontmatter,
      body: document.body,
      ...(action === 'save' || action === 'finish'
        ? {}
        : {
            action,
            ...(action === 'create_pr'
              ? {
                  expectedPullRequestTarget: expectedPullRequestTarget(summary),
                }
              : {}),
          }),
    },
  )
  const submit = async (): Promise<AsyncActionOutcome> =>
    new Promise((resolve) => {
      operation.match(
        (value) => {
          void run(value).then((result) => {
            result.match(
              (response) => {
                onSuccess(response)
                resolve({ status: 'reviewDocumentActionSucceeded' })
              },
              (error) => {
                onError(error)
                if (
                  action === 'create_pr' &&
                  'code' in error &&
                  error.code === 'review_document_changed'
                ) {
                  resolve({
                    status: 'prConflict',
                    message:
                      'The agent rewrote the draft. Your edits are still in the panel.',
                  })
                } else {
                  resolve({
                    status: 'reviewDocumentActionFailed',
                    error: error.message,
                    ...(error.retryable === undefined
                      ? {}
                      : { retryable: error.retryable }),
                  })
                }
              },
            )
          })
        },
        (error) => {
          onError(error)
          resolve({
            status: 'reviewDocumentActionFailed',
            error: error.message,
          })
        },
      )
    })

  if (action === 'save' || action === 'finish') {
    void submit()
    return
  }
  const runAction = () => {
    setState((current) => {
      const state = current[document.id]
      return state === undefined || state.sessionId !== sessionId
        ? current
        : {
            ...current,
            [document.id]: {
              ...state,
              saveStatus: 'submitting',
              saveError: null,
              pendingAction: action,
            },
          }
    })
    return submit()
  }
  if (feedback === null) {
    void runAction()
    return
  }
  feedback.start({
    kind: 'review_document',
    reviewDocumentAction: directActionLabel(action, summary),
    sessionId,
    sessionTitle,
    ...(timelineIndex === undefined ? {} : { timelineIndex }),
    ...(action === 'create_pr' && onOpenDraftConflict !== undefined
      ? { onOpenDraftConflict }
      : {}),
    run: runAction,
  })
}

function directActionLabel(
  action: ReviewDocumentAction,
  summary: ReviewDocumentSummary,
) {
  return reviewDocumentActionLabel(action, summary)
}

function expectedPullRequestTarget(
  summary: ReviewDocumentSummary,
): ExpectedPullRequestTarget {
  if (summary.target.pullRequestLookupUnavailable === true) {
    return { kind: 'unknown' }
  }
  if (summary.target.pullRequestNumber !== undefined) {
    return { kind: 'existing', number: summary.target.pullRequestNumber }
  }
  return { kind: 'new' }
}

export function frontmatterForReviewFinish(
  frontmatter: JsonValue,
  translate: boolean,
  preserveSubmit = false,
) {
  if (
    typeof frontmatter !== 'object' ||
    frontmatter === null ||
    Array.isArray(frontmatter)
  ) {
    return frontmatter
  }
  const next = { ...frontmatter }
  if (!preserveSubmit && typeof next['submit'] === 'boolean')
    next['submit'] = false
  const steps = next['steps']
  if (typeof steps === 'object' && steps !== null && !Array.isArray(steps)) {
    next['steps'] = {
      ...steps,
      ...(typeof steps['submit'] === 'boolean' ? { submit: false } : {}),
      ...(typeof steps['ready-for-translation'] === 'boolean'
        ? { 'ready-for-translation': translate }
        : {}),
    }
  }
  return next
}
