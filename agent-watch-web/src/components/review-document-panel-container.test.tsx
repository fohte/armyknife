import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { page } from 'vitest/browser'

import type { ReviewDocumentState } from '#components/review-document-operation'
import { ReviewDocumentPanelContainer } from '#components/review-document-panel-container'
import type { SessionOperation } from '#session-operation-types'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  container.remove()
})

const summary = {
  id: 'fixture-review',
  kind: 'pr_draft' as const,
  target: {},
  canSave: true,
  canFinish: true,
}

const edited = {
  id: 'fixture-review',
  revision: 'fixture-revision',
  frontmatter: {
    title: 'Fixture title',
    steps: { 'ready-for-translation': false, submit: false },
  },
  body: 'Body edited after the refusal',
}

it.each([
  {
    name: 'a direct action',
    unresponsiveAction: 'create_pr' as const,
    refusedButtonLabel: 'Create PR',
    discardButton: 'Discard tmux input and create the PR',
    expected: {
      type: 'review_document_action',
      action: 'create_pr',
      expectedPullRequestTarget: { kind: 'new' },
    },
  },
  {
    name: 'sending back',
    unresponsiveAction: 'finish' as const,
    refusedButtonLabel: 'Send back',
    discardButton: 'Discard tmux input and send back',
    expected: { type: 'review_document_finish' },
  },
  {
    name: 'approving for translation',
    body: '拒否の後に編集した本文',
    unresponsiveAction: 'finish' as const,
    refusedButtonLabel: 'Approve for translation',
    discardButton: 'Discard tmux input and approve for translation',
    expected: {
      type: 'review_document_finish',
      frontmatter: {
        title: 'Fixture title',
        steps: { 'ready-for-translation': true, submit: false },
      },
    },
  },
])(
  'reruns $name with the current content and discards the editor input',
  async ({
    unresponsiveAction,
    refusedButtonLabel,
    discardButton,
    body = edited.body,
    expected,
  }) => {
    const state: ReviewDocumentState = {
      sessionId: 'fixture-session',
      reviewDocumentId: edited.id,
      document: { ...edited, body },
      loadedDocument: { ...edited, body: 'Original body' },
      error: null,
      loading: false,
      refreshError: null,
      refreshAfterAction: false,
      saveStatus: 'idle',
      saveError: null,
      newerVersionAvailable: false,
      refusedButtonLabel,
      unresponsiveAction,
      view: 'preview',
    }
    const operations: SessionOperation[] = []
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentPanelContainer
          sessionId="fixture-session"
          sessionTitle="Fixture session"
          summary={summary}
          state={state}
          setStates={() => undefined}
          updateState={() => undefined}
          invalidateReads={() => undefined}
          refreshDocument={() => undefined}
          run={(operation) => {
            operations.push(operation)
            return new Promise(() => undefined)
          }}
          feedback={null}
          isMobile={false}
          onSelectDocument={() => undefined}
          onOpenConflict={() => undefined}
        />,
      ),
    )

    await act(async () => {
      await page.getByRole('button', { name: discardButton }).click()
    })

    expect(operations).toEqual([
      {
        sessionId: 'fixture-session',
        id: 'fixture-review',
        revision: 'fixture-revision',
        frontmatter: edited.frontmatter,
        body,
        discardUnresponsiveEditor: true,
        ...expected,
      },
    ])
  },
)
