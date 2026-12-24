import type { Dispatch, SetStateAction } from 'react'

import {
  type AsyncActionOutcome,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { type ReviewDocumentResponse } from '#components/conversation-pane-response'
import { formatSessionLocalTime } from '#components/format-session-time'
import { githubReferenceOfUrl } from '#components/markdown-references'
import {
  reviewDocumentActionLabel,
  reviewDocumentDidLabel,
} from '#components/review-document-action-label'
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
  // The button that was refused because of the editor in tmux.
  refusedButtonLabel?: string | undefined
  // Set when that editor did not respond, so that discarding its input can
  // rerun the refused operation.
  unresponsiveAction?: 'finish' | ReviewDocumentAction | undefined
  pendingAction?: ReviewDocumentAction | undefined
  newerVersionAvailable: boolean
  latestDocument?: ReviewDocumentResponse | null
  latestUpdatedAt?: string | null
  prConflictPending?: boolean
  syncedAt?: string | null
  conflictView?: 'none' | 'compare' | 'reedit'
  previousEdits?: readonly ReviewDocumentPreviousEdit[]
  reeditLoadedAt?: string | null
  reeditBannerDismissed?: boolean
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
    invalidateReads,
    refreshDocument,
    onOpenDraftConflict,
    conflictActionLabel,
    buttonLabel,
    discardUnresponsiveEditor = false,
  }: {
    frontmatter?: JsonValue
    invalidateReads?: ((documentId: string) => void) | undefined
    refreshDocument?: (() => void) | undefined
    onOpenDraftConflict?: (() => void) | undefined
    conflictActionLabel?: string | undefined
    buttonLabel?: string | undefined
    discardUnresponsiveEditor?: boolean
  } = {},
) {
  const requestedAt = Date.now()
  const pressedButtonLabel = buttonLabel ?? actionFeedbackLabel(action, summary)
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
        refusedButtonLabel: undefined,
        unresponsiveAction: undefined,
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
  const onError = (error: Error): string | null => {
    const isDraftConflict = isReviewDocumentRevisionConflict(error)
    const editorRefusal = reviewEditorRefusal(error)
    const showsError = !isDraftConflict && editorRefusal === null
    // The endpoint exposes the revision, not the draft's modification time.
    const conflictDetectedAt = new Date().toISOString()
    setState((current) => {
      const state = current[document.id]
      return state === undefined || state.sessionId !== sessionId
        ? current
        : {
            ...current,
            [document.id]: {
              ...state,
              ...(!isDraftConflict &&
              'revision' in error &&
              typeof error.revision === 'string' &&
              state.document !== null
                ? {
                    document: {
                      ...state.document,
                      revision: error.revision,
                    },
                  }
                : {}),
              saveStatus: showsError ? 'error' : 'idle',
              saveError: showsError ? error.message : null,
              ...(editorRefusal === null
                ? {}
                : { refusedButtonLabel: pressedButtonLabel }),
              // Save never ends the review, so the editor cannot refuse it.
              ...(editorRefusal === 'editorUnresponsive' && action !== 'save'
                ? { unresponsiveAction: action }
                : {}),
              ...(isDraftConflict
                ? {
                    newerVersionAvailable: true,
                    latestDocument: null,
                    latestUpdatedAt: conflictDetectedAt,
                    prConflictPending: true,
                    conflictView: 'none',
                    reeditBannerDismissed: false,
                    refreshError: null,
                  }
                : {}),
              ...(isDraftConflict ? { refreshAfterAction: false } : {}),
              pendingAction: undefined,
            },
          }
    })
    if (isDraftConflict) {
      invalidateReads?.(document.id)
      refreshDocument?.()
    }
    return isDraftConflict ? conflictDetectedAt : null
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
      ...(discardUnresponsiveEditor ? { discardUnresponsiveEditor: true } : {}),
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
                const result =
                  action === 'save' || action === 'finish'
                    ? undefined
                    : actionResult(action, summary, response)
                resolve({
                  status: 'reviewDocumentActionSucceeded',
                  ...(result === undefined ? {} : { result }),
                })
              },
              (error) => {
                const conflictDetectedAt = onError(error)
                const editorRefusal = reviewEditorRefusal(error)
                const refusal: AsyncActionOutcome | null =
                  conflictDetectedAt !== null
                    ? conflictOutcome(action, conflictDetectedAt, summary)
                    : editorRefusal === null
                      ? null
                      : { status: editorRefusal }
                if (refusal === null) {
                  resolve({
                    status: 'reviewDocumentActionFailed',
                    error: error.message,
                    ...(error.retryable === undefined
                      ? {}
                      : { retryable: error.retryable }),
                  })
                  return
                }
                // Save and Finish have no running line to resolve into.
                if (action === 'save' || action === 'finish') {
                  startRefusalToast(
                    refusal,
                    conflictDetectedAt === null
                      ? pressedButtonLabel
                      : conflictActionLabel,
                  )
                }
                resolve(refusal)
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
              refusedButtonLabel: undefined,
              unresponsiveAction: undefined,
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
    reviewDocumentId: document.id,
    sessionId,
    sessionTitle,
    ...(onOpenDraftConflict !== undefined ? { onOpenDraftConflict } : {}),
    run: runAction,
  })

  function startRefusalToast(
    outcome: AsyncActionOutcome,
    actionLabel: string | undefined,
  ) {
    if (feedback === null) return
    feedback.start({
      kind: 'review_document',
      reviewDocumentAction: actionFeedbackLabel(action, summary, actionLabel),
      reviewDocumentId: document.id,
      sessionId,
      sessionTitle,
      // This starts after the response, but the line belongs where the user
      // made the request.
      positionedAt: requestedAt,
      ...(onOpenDraftConflict === undefined ? {} : { onOpenDraftConflict }),
      run: () => Promise.resolve(outcome),
    })
  }
}

// Undefined when the response does not say which issue or pull request it was.
function actionResult(
  action: ReviewDocumentAction,
  summary: ReviewDocumentSummary,
  response: unknown,
) {
  if (
    typeof response !== 'object' ||
    response === null ||
    !('url' in response) ||
    typeof response.url !== 'string'
  ) {
    return undefined
  }
  const reference = githubReferenceOfUrl(response.url)
  return reference === undefined
    ? undefined
    : {
        did: reviewDocumentDidLabel(action, summary),
        reference,
        url: response.url,
      }
}

function isReviewDocumentRevisionConflict(error: Error) {
  return 'code' in error && error.code === 'review_document_changed'
}

function reviewEditorRefusal(error: Error) {
  const code = 'code' in error ? error.code : undefined
  return code === 'review_editor_unsaved'
    ? 'editorUnsaved'
    : code === 'review_editor_unresponsive'
      ? 'editorUnresponsive'
      : null
}

function conflictOutcome(
  action: 'save' | 'finish' | ReviewDocumentAction,
  updatedAt: string,
  summary: ReviewDocumentSummary,
): AsyncActionOutcome {
  const time = formatSessionLocalTime(updatedAt) ?? updatedAt
  const nextStep =
    action !== 'create_pr'
      ? 'continue'
      : summary.target.pullRequestNumber !== undefined
        ? 'update the PR'
        : summary.target.pullRequestLookupUnavailable === true
          ? 'submit the PR'
          : 'create the PR'
  const message = `The agent rewrote this draft at ${time}, after you opened it. Your edits are still in the panel. Compare them with the latest, pick one, then ${nextStep === 'continue' ? 'continue.' : `${nextStep}.`}`
  return action === 'create_pr'
    ? { status: 'prConflict', message }
    : { status: 'draftConflict', message }
}

function actionFeedbackLabel(
  action: 'save' | 'finish' | ReviewDocumentAction,
  summary: ReviewDocumentSummary,
  actionLabel?: string,
) {
  if (actionLabel !== undefined) return actionLabel
  if (action === 'save') return 'Save draft'
  if (action === 'finish') {
    return summary.kind === 'pr_draft'
      ? 'Approve for translation'
      : 'Approve draft'
  }
  return directActionLabel(action, summary)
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
) {
  if (
    typeof frontmatter !== 'object' ||
    frontmatter === null ||
    Array.isArray(frontmatter)
  ) {
    return frontmatter
  }
  const next = { ...frontmatter }
  if (typeof next['submit'] === 'boolean') next['submit'] = false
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
