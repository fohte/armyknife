import { err, ok } from 'neverthrow'
import type { Dispatch, SetStateAction } from 'react'
import { expect, it, vi } from 'vitest'

import {
  type AsyncAction,
  type AsyncActionOutcome,
  type StartAsyncActionOptions,
  type useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { createCommandRunTracker } from '#command-runs'
import { copyAsyncAction } from '#components/async-action-item-copy'
import { reviewDocumentActionLabel } from '#components/review-document-action-label'
import {
  frontmatterForReviewFinish,
  hasUnsavedReviewDocumentChanges,
  requestReviewDocumentAction,
  type ReviewDocumentState,
  type ReviewDocumentStates,
} from '#components/review-document-operation'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import type { useSessionOperations } from '#session-operation-context'
import type { ReviewDocumentAction } from '#session-operation-types'

it('uses the existing PR number in the direct action label', () => {
  const labels = () => ({
    create: reviewDocumentActionLabel('create_pr'),
    update: reviewDocumentActionLabel('create_pr', {
      target: { pullRequestNumber: 73 },
    }),
    unavailable: reviewDocumentActionLabel('create_pr', {
      target: { pullRequestLookupUnavailable: true },
    }),
  })
  expect(labels()).toEqual({
    create: 'Create PR',
    update: 'Update PR #73',
    unavailable: 'Submit PR',
  })
})

it.each([
  {
    name: 'sends the existing PR number',
    target: { pullRequestNumber: 318 },
    expectedPullRequestTarget: { kind: 'existing', number: 318 },
  },
  {
    name: 'keeps an unavailable PR lookup unknown',
    target: { pullRequestLookupUnavailable: true },
    expectedPullRequestTarget: { kind: 'unknown' },
  },
])('$name', async ({ target, expectedPullRequestTarget }) => {
  const calls: unknown[] = []
  const run: ReturnType<typeof useSessionOperations>['run'] = (operation) => {
    calls.push(operation)
    return Promise.resolve(
      ok({ success: true, revision: 'next-fixture-revision' }),
    )
  }

  requestReviewDocumentAction(
    'fixture-session',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
    {
      id: 'fixture-review',
      kind: 'pr_draft',
      target,
      canSave: true,
      canFinish: true,
    },
    'create_pr',
    () => undefined,
    run,
    'Fixture session',
    null,
    {
      invalidateReads: (documentId) =>
        calls.push({ type: 'invalidated_read', documentId }),
    },
  )
  await Promise.resolve()

  expect(calls).toEqual([
    {
      type: 'review_document_action',
      sessionId: 'fixture-session',
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
      action: 'create_pr',
      expectedPullRequestTarget,
    },
    {
      type: 'invalidated_read',
      documentId: 'fixture-review',
    },
  ])
})

it.each([
  {
    name: 'marks a Japanese PR draft ready for translation',
    frontmatter: {
      submit: true,
      steps: { 'ready-for-translation': false, submit: true },
    },
    translate: true,
    expected: {
      submit: false,
      steps: { 'ready-for-translation': true, submit: false },
    },
  },
  {
    name: 'clears approval flags when sending a draft back',
    frontmatter: {
      submit: true,
      steps: { 'ready-for-translation': true, submit: true },
    },
    translate: false,
    expected: {
      submit: false,
      steps: { 'ready-for-translation': false, submit: false },
    },
  },
  {
    name: 'clears the approval of a new issue draft that is sent back',
    frontmatter: { title: 'Fixture issue title', submit: true },
    translate: false,
    expected: { title: 'Fixture issue title', submit: false },
  },
])('$name', ({ frontmatter, translate, expected }) => {
  expect(frontmatterForReviewFinish(frontmatter, translate)).toEqual(expected)
})

it('keeps the approved frontmatter in sync with the loaded snapshot', async () => {
  const document = {
    id: 'fixture-review',
    revision: 'fixture-revision',
    frontmatter: {
      submit: true,
      steps: { 'ready-for-translation': false, submit: true },
    },
    body: 'Fixture body',
  }
  const reviewState = {
    sessionId: 'fixture-session',
    reviewDocumentId: document.id,
    document,
    loadedDocument: document,
    error: null,
    loading: false,
    refreshError: null,
    refreshAfterAction: false,
    saveStatus: 'idle' as const,
    saveError: null,
    newerVersionAvailable: false,
    view: 'preview' as const,
  }
  let states: ReviewDocumentStates = { [document.id]: reviewState }
  let markSaved: () => void = () => {}
  const saved = new Promise<void>((resolve) => {
    markSaved = resolve
  })
  const setState: Dispatch<SetStateAction<ReviewDocumentStates>> = (update) => {
    states = typeof update === 'function' ? update(states) : update
    if (states[document.id]?.saveStatus === 'saved') markSaved()
  }
  const run: ReturnType<typeof useSessionOperations>['run'] = () =>
    Promise.resolve(ok({ success: true, revision: 'next-fixture-revision' }))
  const finishedFrontmatter = frontmatterForReviewFinish(
    document.frontmatter,
    true,
  )

  requestReviewDocumentAction(
    'fixture-session',
    document,
    {
      id: document.id,
      kind: 'pr_draft',
      target: {
        repository: 'sample-owner/sample-repo',
        branch: 'feature/example',
      },
      canSave: true,
      canFinish: true,
    },
    'finish',
    setState,
    run,
    'Fixture session',
    null,
    { frontmatter: finishedFrontmatter },
  )
  await saved

  const snapshot = () => {
    const state = states[document.id]
    return {
      documentFrontmatter: state?.document?.frontmatter ?? null,
      documentRevision: state?.document?.revision ?? null,
      loadedFrontmatter: state?.loadedDocument?.frontmatter ?? null,
      loadedRevision: state?.loadedDocument?.revision ?? null,
      unsavedChanges:
        state === undefined ? null : hasUnsavedReviewDocumentChanges(state),
    }
  }
  expect(snapshot()).toEqual({
    documentFrontmatter: {
      submit: false,
      steps: { 'ready-for-translation': true, submit: false },
    },
    documentRevision: 'next-fixture-revision',
    loadedFrontmatter: {
      submit: false,
      steps: { 'ready-for-translation': true, submit: false },
    },
    loadedRevision: 'next-fixture-revision',
    unsavedChanges: false,
  })
})

it.each([
  {
    name: 'Save draft',
    action: 'save' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Save draft',
    expectedStatus: 'draftConflict',
    expectedTitle: 'Did not save draft · draft was rewritten',
    expectedNextStep: 'continue',
  },
  {
    name: 'translation approval',
    action: 'finish' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Approve for translation',
    expectedStatus: 'draftConflict',
    expectedTitle: 'Did not approve for translation · draft was rewritten',
    expectedNextStep: 'continue',
  },
  {
    name: 'send back',
    action: 'finish' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    conflictActionLabel: 'Send back',
    expectedLabel: 'Send back',
    expectedStatus: 'draftConflict',
    expectedTitle: 'Did not send back · draft was rewritten',
    expectedNextStep: 'continue',
  },
  {
    name: 'issue creation',
    action: 'create_issue' as const,
    summary: {
      id: 'fixture-review',
      kind: 'draft' as const,
      target: { repository: 'sample-owner/sample-repo' },
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Create issue',
    expectedStatus: 'draftConflict',
    expectedTitle: 'Did not create issue · draft was rewritten',
    expectedNextStep: 'continue',
  },
  {
    name: 'issue comment',
    action: 'post_comment' as const,
    summary: {
      id: 'fixture-review',
      kind: 'issue_comment' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Post comment',
    expectedStatus: 'draftConflict',
    expectedTitle: 'Did not post comment · draft was rewritten',
    expectedNextStep: 'continue',
  },
  {
    name: 'new PR submission',
    action: 'create_pr' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Create PR',
    expectedStatus: 'prConflict',
    expectedTitle: 'Did not create PR · draft was rewritten',
    expectedNextStep: 'create the PR',
  },
  {
    name: 'existing PR update',
    action: 'create_pr' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: { pullRequestNumber: 73 },
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Update PR #73',
    expectedStatus: 'prConflict',
    expectedTitle: 'Did not update PR #73 · draft was rewritten',
    expectedNextStep: 'update the PR',
  },
  {
    name: 'PR submission with unavailable target lookup',
    action: 'create_pr' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: { pullRequestLookupUnavailable: true },
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Submit PR',
    expectedStatus: 'prConflict',
    expectedTitle: 'Did not submit PR · draft was rewritten',
    expectedNextStep: 'submit the PR',
  },
  {
    name: 'review replies',
    action: 'post_replies' as const,
    summary: {
      id: 'fixture-review',
      kind: 'review_replies' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Post replies',
    expectedStatus: 'draftConflict',
    expectedTitle: 'Did not post replies · draft was rewritten',
    expectedNextStep: 'continue',
  },
  {
    name: 'issue update',
    action: 'update_issue' as const,
    summary: {
      id: 'fixture-review',
      kind: 'issue_body' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Update issue',
    expectedStatus: 'draftConflict',
    expectedTitle: 'Did not update issue · draft was rewritten',
    expectedNextStep: 'continue',
  },
] satisfies {
  name: string
  action: 'save' | 'finish' | ReviewDocumentAction
  summary: ReviewDocumentSummary
  conflictActionLabel?: string
  expectedLabel: string
  expectedStatus: 'prConflict' | 'draftConflict'
  expectedTitle: string
  expectedNextStep: string
}[])(
  '$name refreshes and preserves edits after a revision conflict',
  async ({
    action,
    summary,
    conflictActionLabel,
    expectedLabel,
    expectedStatus,
    expectedTitle,
    expectedNextStep,
  }) => {
    const baseDocument = {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Original title' },
      body: 'Original body',
    }
    const editedDocument = { ...baseDocument, body: 'User-edited body' }
    let states: ReviewDocumentStates = {
      [baseDocument.id]: {
        sessionId: 'fixture-session',
        reviewDocumentId: baseDocument.id,
        document: editedDocument,
        loadedDocument: baseDocument,
        error: null,
        loading: false,
        refreshError: null,
        refreshAfterAction: false,
        saveStatus: 'idle',
        saveError: null,
        newerVersionAvailable: false,
        latestDocument: null,
        latestUpdatedAt: null,
        prConflictPending: false,
        syncedAt: null,
        conflictView: 'none',
        previousEdits: [],
        reeditLoadedAt: null,
        reeditBannerDismissed: false,
        view: 'edit',
      },
    }
    let conflictState: ReviewDocumentState | null = null
    let resolveConflict: () => void = () => undefined
    const conflictHandled = new Promise<void>((resolve) => {
      resolveConflict = resolve
    })
    const setState: Dispatch<SetStateAction<ReviewDocumentStates>> = (
      update,
    ) => {
      states = typeof update === 'function' ? update(states) : update
      const state = states[baseDocument.id]
      if (state?.saveStatus === 'idle' && state.prConflictPending === true) {
        conflictState = state
        resolveConflict()
      }
    }
    const {
      feedback,
      starts: feedbackStarts,
      runs: feedbackRuns,
    } = recordingFeedback()
    const run: ReturnType<typeof useSessionOperations>['run'] = () =>
      Promise.resolve(
        err(
          Object.assign(new Error('Draft revision changed.'), {
            code: 'review_document_changed',
            revision: 'server-latest-revision',
          }),
        ),
      )
    const refreshCalls: string[] = []
    const conflictOpener = () => undefined
    // The conflict is detected later than the request, so a fixed request time
    // shows which of the two places the toast's line.
    const requestClock = vi.spyOn(Date, 'now').mockReturnValue(1_000)

    requestReviewDocumentAction(
      'fixture-session',
      editedDocument,
      summary,
      action,
      setState,
      run,
      'Fixture session',
      feedback,
      {
        invalidateReads: (documentId) =>
          refreshCalls.push(`invalidate:${documentId}`),
        refreshDocument: () => refreshCalls.push('refresh'),
        onOpenDraftConflict: conflictOpener,
        ...(conflictActionLabel === undefined ? {} : { conflictActionLabel }),
      },
    )
    requestClock.mockRestore()
    await conflictHandled
    const toastRun = feedbackRuns[0]
    if (toastRun === undefined) throw new Error('Expected a conflict toast')
    const outcome = await toastRun
    const toastOptions = feedbackStarts[0]
    const toastCopy =
      toastOptions !== undefined &&
      (outcome.status === 'draftConflict' || outcome.status === 'prConflict')
        ? copyAsyncAction({
            id: 1,
            kind: 'review_document',
            sessionId: 'fixture-session',
            sessionTitle: 'Fixture session',
            status: outcome.status,
            ...(toastOptions.reviewDocumentAction === undefined
              ? {}
              : { reviewDocumentAction: toastOptions.reviewDocumentAction }),
            message: outcome.message,
            createdAt: 1,
          } satisfies AsyncAction)
        : null
    const snapshot = () => ({
      state: {
        body: conflictState?.document?.body ?? null,
        revision: conflictState?.document?.revision ?? null,
        baseBody: conflictState?.loadedDocument?.body ?? null,
        status: conflictState?.saveStatus ?? null,
        error: conflictState?.saveError ?? null,
        hasNewerVersion: conflictState?.newerVersionAvailable ?? false,
        conflictPending: conflictState?.prConflictPending ?? false,
        conflictView: conflictState?.conflictView ?? null,
        pendingAction: conflictState?.pendingAction ?? null,
        refreshAfterAction: conflictState?.refreshAfterAction ?? null,
      },
      refreshCalls,
      toast: {
        label: toastOptions?.reviewDocumentAction ?? null,
        status: outcome.status,
        message: normalizeConflictMessage(
          outcome.status === 'draftConflict' || outcome.status === 'prConflict'
            ? outcome.message
            : '',
        ),
        hasCompareCallback:
          toastOptions?.onOpenDraftConflict === conflictOpener,
        positionedAt: toastOptions?.positionedAt ?? null,
        copy: toastCopy,
      },
    })

    expect(snapshot()).toEqual({
      state: {
        body: 'User-edited body',
        revision: 'fixture-revision',
        baseBody: 'Original body',
        status: 'idle',
        error: null,
        hasNewerVersion: true,
        conflictPending: true,
        conflictView: 'none',
        pendingAction: null,
        refreshAfterAction: false,
      },
      refreshCalls: ['invalidate:fixture-review', 'refresh'],
      toast: {
        label: expectedLabel,
        status: expectedStatus,
        message: `The agent rewrote this draft at <time>, after you opened it. Your edits are still in the panel. Compare them with the latest, pick one, then ${expectedNextStep}.`,
        hasCompareCallback: true,
        // Only save and finish start their toast after the response.
        positionedAt: action === 'save' || action === 'finish' ? 1_000 : null,
        copy: {
          title: expectedTitle,
          line: expectedTitle,
          icon: 'failure',
        },
      },
    })
  },
)

function normalizeConflictMessage(value: unknown) {
  return typeof value === 'string'
    ? value.replace(/at \d{2}:\d{2}/u, 'at <time>')
    : ''
}

it.each([
  {
    name: 'PR creation',
    action: 'create_pr' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Create PR',
    expectedTitle: 'Did not create PR · editor has unsaved input',
  },
  {
    name: 'PR update',
    action: 'create_pr' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: { pullRequestNumber: 73 },
      canSave: true,
      canFinish: true,
    },
    expectedLabel: 'Update PR #73',
    expectedTitle: 'Did not update PR #73 · editor has unsaved input',
  },
  {
    name: 'send back',
    action: 'finish' as const,
    summary: {
      id: 'fixture-review',
      kind: 'pr_draft' as const,
      target: {},
      canSave: true,
      canFinish: true,
    },
    buttonLabel: 'Send back',
    expectedLabel: 'Send back',
    expectedTitle: 'Did not send back · editor has unsaved input',
  },
  {
    name: 'finishing a plain draft',
    action: 'finish' as const,
    summary: {
      id: 'fixture-review',
      kind: 'draft' as const,
      target: { path: 'docs/example.md' },
      canSave: true,
      canFinish: true,
    },
    buttonLabel: 'Finish',
    expectedLabel: 'Finish',
    expectedTitle: 'Did not finish · editor has unsaved input',
  },
] satisfies {
  name: string
  action: 'finish' | ReviewDocumentAction
  summary: ReviewDocumentSummary
  buttonLabel?: string
  expectedLabel: string
  expectedTitle: string
}[])(
  'refuses $name while the editor has unsaved input, until the next action',
  async ({ action, summary, buttonLabel, expectedLabel, expectedTitle }) => {
    await expectEditorRefusal({
      code: 'review_editor_unsaved',
      status: 'editorUnsaved',
      action,
      summary,
      buttonLabel,
      expectedLabel,
      expectedTitle,
      expectedUnresponsiveAction: undefined,
    })
  },
)

it.each([
  {
    name: 'PR creation',
    action: 'create_pr' as const,
    buttonLabel: undefined,
    expectedLabel: 'Create PR',
    expectedTitle: 'Did not create PR · editor is not responding',
  },
  {
    name: 'send back',
    action: 'finish' as const,
    buttonLabel: 'Send back',
    expectedLabel: 'Send back',
    expectedTitle: 'Did not send back · editor is not responding',
  },
])(
  'refuses $name while the editor is not responding, until the next action',
  async ({ action, buttonLabel, expectedLabel, expectedTitle }) => {
    await expectEditorRefusal({
      code: 'review_editor_unresponsive',
      status: 'editorUnresponsive',
      action,
      summary: {
        id: 'fixture-review',
        kind: 'pr_draft',
        target: {},
        canSave: true,
        canFinish: true,
      },
      buttonLabel,
      expectedLabel,
      expectedTitle,
      expectedUnresponsiveAction: action,
    })
  },
)

async function expectEditorRefusal({
  code,
  status,
  action,
  summary,
  buttonLabel,
  expectedLabel,
  expectedTitle,
  expectedUnresponsiveAction,
}: {
  code: string
  status: 'editorUnsaved' | 'editorUnresponsive'
  action: 'finish' | ReviewDocumentAction
  summary: ReviewDocumentSummary
  buttonLabel: string | undefined
  expectedLabel: string
  expectedTitle: string
  expectedUnresponsiveAction: 'finish' | ReviewDocumentAction | undefined
}) {
  const loadedDocument = {
    id: 'fixture-review',
    revision: 'fixture-revision',
    frontmatter: { title: 'Original title' },
    body: 'Original body',
  }
  const editedDocument = { ...loadedDocument, body: 'User-edited body' }
  let states: ReviewDocumentStates = {
    [loadedDocument.id]: {
      sessionId: 'fixture-session',
      reviewDocumentId: loadedDocument.id,
      document: editedDocument,
      loadedDocument,
      error: null,
      loading: false,
      refreshError: null,
      refreshAfterAction: false,
      saveStatus: 'idle',
      saveError: null,
      newerVersionAvailable: false,
      view: 'edit',
    },
  }
  let resolveRefusal: () => void = () => undefined
  const refused = new Promise<void>((resolve) => {
    resolveRefusal = resolve
  })
  const setState: Dispatch<SetStateAction<ReviewDocumentStates>> = (update) => {
    states = typeof update === 'function' ? update(states) : update
    if (states[loadedDocument.id]?.refusedButtonLabel !== undefined) {
      resolveRefusal()
    }
  }
  const { feedback, starts, runs } = recordingFeedback()
  const refreshCalls: string[] = []
  const requestClock = vi.spyOn(Date, 'now').mockReturnValue(1_000)

  requestReviewDocumentAction(
    'fixture-session',
    editedDocument,
    summary,
    action,
    setState,
    () =>
      Promise.resolve(
        err(Object.assign(new Error('The review editor refused.'), { code })),
      ),
    'Fixture session',
    feedback,
    {
      refreshDocument: () => refreshCalls.push('refresh'),
      ...(buttonLabel === undefined
        ? {}
        : { buttonLabel, conflictActionLabel: 'Send back' }),
    },
  )
  requestClock.mockRestore()
  await refused
  const refusedState = states[loadedDocument.id]
  const outcome = await runs[0]
  const label = starts[0]?.reviewDocumentAction

  requestReviewDocumentAction(
    'fixture-session',
    editedDocument,
    summary,
    'save',
    setState,
    () => new Promise(() => undefined),
    'Fixture session',
    null,
  )

  const snapshot = () => ({
    state: {
      body: refusedState?.document?.body,
      status: refusedState?.saveStatus,
      error: refusedState?.saveError,
      refusedButtonLabel: refusedState?.refusedButtonLabel,
      unresponsiveAction: refusedState?.unresponsiveAction,
      pendingAction: refusedState?.pendingAction,
    },
    afterNextAction: {
      refusedButtonLabel: states[loadedDocument.id]?.refusedButtonLabel,
      unresponsiveAction: states[loadedDocument.id]?.unresponsiveAction,
    },
    refreshCalls,
    lines: starts.length,
    line: {
      label,
      outcome,
      positionedAt: starts[0]?.positionedAt,
      copy:
        label === undefined || outcome === undefined
          ? null
          : copyAsyncAction({
              id: 1,
              kind: 'review_document',
              sessionId: 'fixture-session',
              sessionTitle: 'Fixture session',
              status: outcome.status,
              reviewDocumentAction: label,
              createdAt: 1,
            }),
    },
  })
  expect(snapshot()).toEqual({
    state: {
      body: 'User-edited body',
      status: 'idle',
      error: null,
      refusedButtonLabel: expectedLabel,
      unresponsiveAction: expectedUnresponsiveAction,
      pendingAction: undefined,
    },
    afterNextAction: {
      refusedButtonLabel: undefined,
      unresponsiveAction: undefined,
    },
    refreshCalls: [],
    lines: 1,
    line: {
      label: expectedLabel,
      outcome: { status },
      // Only finish starts its line after the response.
      positionedAt: action === 'finish' ? 1_000 : undefined,
      copy: {
        title: expectedTitle,
        line: expectedTitle,
        icon: 'failure',
      },
    },
  })
}

const commentUrl =
  'https://github.com/sample-owner/sample-repo/issues/12#issuecomment-345'
const issueUrl = 'https://github.com/sample-owner/sample-repo/issues/12'
const pullRequestUrl = 'https://github.com/sample-owner/sample-repo/pull/73'

it.each([
  {
    name: 'a posted comment',
    action: 'post_comment' as const,
    target: {},
    url: commentUrl,
    did: 'Posted comment on',
    reference: 'sample-owner/sample-repo#12',
  },
  {
    name: 'a created issue',
    action: 'create_issue' as const,
    target: {},
    url: issueUrl,
    did: 'Created',
    reference: 'sample-owner/sample-repo#12',
  },
  {
    name: 'an updated issue',
    action: 'update_issue' as const,
    target: {},
    url: issueUrl,
    did: 'Updated',
    reference: 'sample-owner/sample-repo#12',
  },
  {
    name: 'a created PR',
    action: 'create_pr' as const,
    target: {},
    url: pullRequestUrl,
    did: 'Created',
    reference: 'sample-owner/sample-repo#73',
  },
  {
    name: 'an updated PR',
    action: 'create_pr' as const,
    target: { pullRequestNumber: 73 },
    url: pullRequestUrl,
    did: 'Updated',
    reference: 'sample-owner/sample-repo#73',
  },
  {
    name: 'a submitted PR',
    action: 'create_pr' as const,
    target: { pullRequestLookupUnavailable: true },
    url: pullRequestUrl,
    did: 'Submitted',
    reference: 'sample-owner/sample-repo#73',
  },
  {
    name: 'posted replies',
    action: 'post_replies' as const,
    target: {},
    url: pullRequestUrl,
    did: 'Posted replies on',
    reference: 'sample-owner/sample-repo#73',
  },
])(
  'links the result of $name',
  async ({ action, target, url, did, reference }) => {
    expect(await succeededOutcome(action, target, { url })).toEqual({
      status: 'reviewDocumentActionSucceeded',
      result: { did, reference, url },
    })
  },
)

it.each([
  { name: 'no URL', response: {} },
  {
    name: 'a URL outside GitHub',
    response: { url: 'https://example.com/sample-owner/sample-repo/issues/12' },
  },
  {
    name: 'a URL of something else on GitHub',
    response: { url: 'https://github.com/sample-owner/sample-repo' },
  },
])('has no result link for a response with $name', async ({ response }) => {
  expect(await succeededOutcome('post_comment', {}, response)).toEqual({
    status: 'reviewDocumentActionSucceeded',
  })
})

function succeededOutcome(
  action: ReviewDocumentAction,
  target: ReviewDocumentSummary['target'],
  response: Record<string, unknown>,
) {
  const { feedback, runs } = recordingFeedback()
  requestReviewDocumentAction(
    'fixture-session',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: {},
      body: 'Fixture body',
    },
    {
      id: 'fixture-review',
      kind: 'draft',
      target,
      canSave: true,
      canFinish: true,
    },
    action,
    () => undefined,
    () => Promise.resolve(ok({ success: true, ...response })),
    'Fixture session',
    feedback,
  )
  return runs[0]
}

function recordingFeedback() {
  const starts: StartAsyncActionOptions[] = []
  const runs: Promise<AsyncActionOutcome>[] = []
  const feedback: NonNullable<
    ReturnType<typeof useOptionalAsyncActionFeedback>
  > = {
    actions: [],
    commandRuns: createCommandRunTracker(),
    toastIds: [],
    activityOpen: false,
    activityPosition: null,
    toastBottomOffset: null,
    setToastBottomOffset: () => undefined,
    pendingMergeRetryActionIds: [],
    pendingCommandOutputActionIds: [],
    activeMergeRetryConfirmationActionId: null,
    pendingOpenDraftActionId: null,
    start: (options: StartAsyncActionOptions) => {
      starts.push(options)
      runs.push(options.run(() => undefined))
      return starts.length
    },
    recordUntilDoneActions: () => undefined,
    retry: () => undefined,
    retryWith: () => undefined,
    requestMergeRetryConfirmation: () => undefined,
    consumeMergeRetryConfirmation: () => undefined,
    finishMergeRetryConfirmation: () => undefined,
    requestCommandOutput: () => undefined,
    consumeCommandOutput: () => undefined,
    requestOpenDraft: () => undefined,
    consumeOpenDraft: () => undefined,
    dismissToast: () => undefined,
    cancel: () => undefined,
    clearFinished: () => undefined,
    openActivity: () => undefined,
    closeActivity: () => undefined,
    closeWithWorktree: () => undefined,
    discardChanges: () => undefined,
    reviewDiscardAgain: () => undefined,
    openInTerminal: () => undefined,
    openSession: () => undefined,
    openDraftConflict: () => undefined,
    presentToast: () => undefined,
  }
  return { feedback, starts, runs }
}
