import { ok } from 'neverthrow'
import type { Dispatch, SetStateAction } from 'react'
import { expect, it } from 'vitest'

import { reviewDocumentActionLabel } from '#components/review-document-action-label'
import {
  frontmatterForReviewFinish,
  hasUnsavedReviewDocumentChanges,
  requestReviewDocumentAction,
  type ReviewDocumentStates,
} from '#components/review-document-operation'
import type { useSessionOperations } from '#session-operation-context'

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
      isEditor: true,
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
    preserveSubmit: false,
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
    preserveSubmit: false,
    expected: {
      submit: false,
      steps: { 'ready-for-translation': false, submit: false },
    },
  },
  {
    name: 'preserves issue approval when finishing a new issue draft',
    frontmatter: { title: 'Fixture issue title', submit: true },
    translate: false,
    preserveSubmit: true,
    expected: { title: 'Fixture issue title', submit: true },
  },
])('$name', ({ frontmatter, translate, preserveSubmit, expected }) => {
  expect(
    frontmatterForReviewFinish(frontmatter, translate, preserveSubmit),
  ).toEqual(expected)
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
      isEditor: true,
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
