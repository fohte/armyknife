import '#components/async-action-feedback-host.css'
import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import type { AsyncAction } from '#async-action-feedback'
import { AsyncActionItem } from '#components/async-action-item'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'

let container: HTMLDivElement
let root: Root | null = null

const failedCloseAction: AsyncAction = {
  id: 1,
  kind: 'close',
  discardable: true,
  sessionId: 'example-close-session',
  sessionTitle: 'Review the notification route',
  status: 'closeFailed',
  error: 'The example workspace could not be closed.',
  checks: {
    path: '~/work/example-service',
    files: [],
    changes: [],
    commits: [],
    branch: 'feature/example-route',
    merged: true,
    reason: null,
    processes: [
      { pid: 23451, name: 'example server' },
      { pid: 23452, name: 'example worker' },
    ],
    commitInspectionUnavailable: false,
    processInspectionUnavailable: false,
    worktrees: [
      {
        sessionId: 'example-close-session',
        path: '~/work/example-service',
        changes: [],
        commits: [],
        commitInspectionUnavailable: false,
        branch: 'feature/example-route',
      },
    ],
  },
  createdAt: 1_799_000_000_000,
}

const failedMergeAction: AsyncAction = {
  id: 2,
  kind: 'merge',
  sessionId: 'example-merge-session',
  sessionTitle: 'Review the rollout monitor',
  pullRequestNumber: 48,
  status: 'mergeFailed',
  error:
    'The example branch changed after the latest review. Confirm the new version before merging.',
  createdAt: 1_799_000_000_003,
}

const failedUntilDoneAction: AsyncAction = {
  id: 3,
  kind: 'until_done',
  sessionId: 'example-wait-session',
  sessionTitle: 'Review the example rollout',
  untilDoneTarget: 'PR #43',
  status: 'untilDoneFailed',
  error: 'The example request was closed without merging.',
  createdAt: 1_799_000_000_006,
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('keeps discard and close failure controls aligned on desktop and phone', async () => {
  await page.viewport(1440, 900)
  container.style.width = '400px'
  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionItem
        action={failedCloseAction}
        form="row"
        onRetry={() => undefined}
        onCloseKeepWorktree={() => undefined}
        onDiscardChanges={() => undefined}
        onOpenInTerminal={() => undefined}
      />,
    )
  })

  const desktop = () => {
    const options = container.querySelector<HTMLElement>(
      '.async-action-controls--close-options',
    )
    const secondary = container.querySelector<HTMLElement>(
      '.async-action-controls--close-secondary',
    )
    const buttons = Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.async-action-controls--close-options button, .async-action-controls--close-secondary button',
      ),
    )
    const [keepButton, discardButton, retryButton, terminalButton] = buttons
    if (
      options === null ||
      secondary === null ||
      buttons.length !== 4 ||
      keepButton === undefined ||
      discardButton === undefined ||
      retryButton === undefined ||
      terminalButton === undefined
    ) {
      throw new Error('The close failure controls are missing')
    }
    const keep = keepButton.getBoundingClientRect()
    const discard = discardButton.getBoundingClientRect()
    const retry = retryButton.getBoundingClientRect()
    const terminal = terminalButton.getBoundingClientRect()
    return {
      discardSharesRowWithKeep: Math.abs(keep.y - discard.y) < 1,
      retrySharesRowWithDetails: Math.abs(retry.y - terminal.y) < 1,
      buttonsUseTextWidths: [keep, discard, retry, terminal].every(
        (rect) =>
          rect.width <
          (rect === keep || rect === discard
            ? options.getBoundingClientRect().width
            : secondary.getBoundingClientRect().width),
      ),
      bothGroupsAlignLeft:
        Math.abs(keep.x - options.getBoundingClientRect().x) < 1 &&
        Math.abs(retry.x - secondary.getBoundingClientRect().x) < 1,
    }
  }

  const desktopLayout = desktop()
  await page.viewport(390, 844)
  container.style.width = '390px'
  const phoneLayout = () => {
    const options = container.querySelector<HTMLElement>(
      '.async-action-controls--close-options',
    )
    const secondary = container.querySelector<HTMLElement>(
      '.async-action-controls--close-secondary',
    )
    const buttons = Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.async-action-controls--close-options button, .async-action-controls--close-secondary button',
      ),
    )
    const [keepButton, discardButton, retryButton, terminalButton] = buttons
    if (
      options === null ||
      secondary === null ||
      buttons.length !== 4 ||
      keepButton === undefined ||
      discardButton === undefined ||
      retryButton === undefined ||
      terminalButton === undefined
    ) {
      throw new Error('The phone close failure controls are missing')
    }
    const keep = keepButton.getBoundingClientRect()
    const discard = discardButton.getBoundingClientRect()
    const retry = retryButton.getBoundingClientRect()
    const terminal = terminalButton.getBoundingClientRect()
    return {
      discardAndKeepShareRow: Math.abs(keep.y - discard.y) < 1,
      retryAndTerminalShareRow: Math.abs(retry.y - terminal.y) < 1,
      secondaryIsBelowOptions: retry.y > keep.bottom,
      buttonsAre44pxTall: [keep, discard, retry, terminal].every(
        (rect) => rect.height === 44,
      ),
    }
  }

  const snapshot = () => ({ desktop: desktopLayout, phone: phoneLayout() })
  const expected = {
    desktop: {
      discardSharesRowWithKeep: true,
      retrySharesRowWithDetails: true,
      buttonsUseTextWidths: true,
      bothGroupsAlignLeft: true,
    },
    phone: {
      discardAndKeepShareRow: true,
      retryAndTerminalShareRow: true,
      secondaryIsBelowOptions: true,
      buttonsAre44pxTall: true,
    },
  }
  expect(snapshot()).toEqual(expected)
})

it('splits failed until-done Activity controls evenly on a phone', async () => {
  await page.viewport(390, 844)
  container.style.width = '390px'
  root = createRoot(container)
  act(() => {
    root?.render(
      <div className="async-action-activity-list">
        <div>
          <AsyncActionItem
            action={failedUntilDoneAction}
            form="row"
            onOpenSession={() => undefined}
            onDetails={() => undefined}
          />
        </div>
      </div>,
    )
  })

  const controls = container.querySelector<HTMLElement>(
    '.async-action-controls--until-done-failed',
  )
  const buttons = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.async-action-controls--until-done-failed button',
    ),
  )
  const [openButton, detailsButton] = buttons
  if (
    controls === null ||
    buttons.length !== 2 ||
    openButton === undefined ||
    detailsButton === undefined
  ) {
    throw new Error('The failed until-done Activity controls are missing')
  }

  const controlsRect = controls.getBoundingClientRect()
  const openRect = openButton.getBoundingClientRect()
  const detailsRect = detailsButton.getBoundingClientRect()
  const snapshot = () => ({
    labels: buttons.map((button) => button.textContent),
    shareRow: Math.abs(openRect.y - detailsRect.y) < 1,
    equalWidths: Math.abs(openRect.width - detailsRect.width) < 1,
    fillRow:
      Math.abs(openRect.left - controlsRect.left) < 1 &&
      Math.abs(detailsRect.right - controlsRect.right) < 1,
  })
  expect(snapshot()).toEqual({
    labels: ['Open', 'Details'],
    shareRow: true,
    equalWidths: true,
    fillRow: true,
  })
})

it('opens the discard confirmation from a close failure', async () => {
  const onDiscardChanges = vi.fn()
  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionItem
        action={failedCloseAction}
        form="toast"
        onDiscardChanges={onDiscardChanges}
      />,
    )
  })

  const discardButton = Array.from(container.querySelectorAll('button')).find(
    (button) => button.textContent === 'Discard changes…',
  )
  if (discardButton === undefined) {
    throw new Error('Expected the discard action')
  }
  const keepButton = Array.from(container.querySelectorAll('button')).find(
    (button) => button.textContent === 'Keep worktree',
  )
  const detailsButton = Array.from(container.querySelectorAll('button')).find(
    (button) => button.textContent === 'Details',
  )
  await userEvent.click(discardButton)

  const snapshot = () => ({
    keepText: keepButton?.textContent ?? null,
    keepLabel: keepButton?.getAttribute('aria-label') ?? null,
    discardLabel: discardButton.getAttribute('aria-label'),
    detailsLabel: detailsButton?.getAttribute('aria-label') ?? null,
    calls: onDiscardChanges.mock.calls,
  })
  expect(snapshot()).toEqual({
    keepText: 'Keep worktree',
    keepLabel: 'Close and keep worktree',
    discardLabel: 'Discard changes and close…',
    detailsLabel: 'Details in Activity',
    calls: [[]],
  })
})

it('does not offer discard when no linked worktree will be removed', () => {
  const checks = failedCloseAction.checks
  if (checks === undefined) throw new Error('Expected close checks')
  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionItem
        action={{
          ...failedCloseAction,
          checks: { ...checks, worktrees: [] },
        }}
        form="toast"
        onDiscardChanges={() => undefined}
      />,
    )
  })

  expect(
    Array.from(container.querySelectorAll('button')).find(
      (button) => button.textContent === 'Discard changes…',
    ) ?? null,
  ).toBe(null)
})

it('shows merge failure detail and Retry as the desktop design does', async () => {
  await page.viewport(1440, 900)
  container.style.width = '400px'
  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionItem
        action={failedMergeAction}
        form="row"
        onRetry={() => undefined}
      />,
    )
  })

  const snapshot = () => {
    const controls = container.querySelector<HTMLElement>(
      '.async-action-controls',
    )
    const retry = container.querySelector<HTMLButtonElement>(
      '.async-action-controls button',
    )
    const error = container.querySelector<HTMLElement>('.async-action-error')
    if (controls === null || retry === null || error === null) {
      throw new Error('The merge failure detail is missing')
    }
    const controlsRect = controls.getBoundingClientRect()
    const retryRect = retry.getBoundingClientRect()
    const lines = document.createRange()
    lines.selectNodeContents(error)
    return {
      errorColor: getComputedStyle(error).color,
      errorLines: lines.getClientRects().length,
      retryUsesTextWidth: retryRect.width < controlsRect.width,
      retryAlignsLeft: Math.abs(retryRect.x - controlsRect.x) < 1,
      retryIs88px: Math.abs(retryRect.width - 88) < 1,
      retryIs44pxTall: retryRect.height === 44,
    }
  }

  const desktop = snapshot()
  await page.viewport(390, 844)
  container.style.width = '390px'
  const phone = snapshot()

  const combinedSnapshot = () => ({ desktop, phone })
  const expected = {
    desktop: {
      errorColor: 'rgb(212, 212, 216)',
      errorLines: 2,
      retryUsesTextWidth: true,
      retryAlignsLeft: true,
      retryIs88px: false,
      retryIs44pxTall: false,
    },
    phone: {
      errorColor: 'rgb(212, 212, 216)',
      errorLines: 2,
      retryUsesTextWidth: true,
      retryAlignsLeft: true,
      retryIs88px: true,
      retryIs44pxTall: true,
    },
  }
  expect(combinedSnapshot()).toEqual(expected)
})

it('hides retry for PR actions that require a new review', () => {
  root = createRoot(container)
  const action = {
    id: 3,
    kind: 'review_document',
    sessionId: 'example-review-session',
    sessionTitle: 'Review the notification route',
    status: 'reviewDocumentActionFailed',
    reviewDocumentAction: 'Update PR #48',
    error:
      'The pull request target changed after approval. Send the draft back for review before submitting again.',
    retryable: false,
    createdAt: 1_799_000_000_006,
  } satisfies AsyncAction

  act(() => {
    root?.render(
      <AsyncActionItem
        action={action}
        form="toast"
        onRetry={() => undefined}
      />,
    )
  })

  const snapshot = () => ({
    buttons: Array.from(
      container.querySelectorAll('.async-action-controls button'),
    ).map((button) => button.textContent),
    error: container.querySelector('.async-action-error')?.textContent ?? null,
  })
  const expected = {
    buttons: [],
    error:
      'The pull request target changed after approval. Send the draft back for review before submitting again.',
  }
  expect(snapshot()).toEqual(expected)
})

it.each([
  {
    status: 'editorUnsaved' as const,
    title: 'Did not create PR · editor has unsaved input',
    buttons: [],
  },
  {
    status: 'editorUnresponsive' as const,
    title: 'Did not create PR · editor is not responding',
    buttons: ['Open draft'],
  },
])(
  'offers neither Retry nor Compare for $status',
  ({ status, title, buttons }) => {
    root = createRoot(container)
    const action = {
      id: 4,
      kind: 'review_document',
      sessionId: 'example-review-session',
      sessionTitle: 'Review the notification route',
      status,
      reviewDocumentAction: 'Create PR',
      createdAt: 1_799_000_000_007,
    } satisfies AsyncAction

    act(() => {
      root?.render(
        <AsyncActionItem
          action={action}
          form="toast"
          onRetry={() => undefined}
          onCompareDraftConflict={() => undefined}
        />,
      )
    })

    const snapshot = () => ({
      buttons: Array.from(
        container.querySelectorAll('.async-action-controls button'),
      ).map((button) => button.textContent),
      content: Array.from(
        container.querySelectorAll('.async-action-item-content > *'),
        (child) => child.textContent,
      ),
    })
    expect(snapshot()).toEqual({
      buttons,
      content: [title, 'Review the notification route', ...buttons],
    })
  },
)

it('shows restart-all success, partial failure, and request error in Activity', () => {
  const actions: AsyncAction[] = [
    {
      id: 5,
      kind: 'restart_all',
      sessionId: 'all-sessions',
      sessionTitle: 'All sessions',
      status: 'restartedAll',
      title: '1 session restarts when idle',
      notes: [{ tone: 'body', text: '2 idle sessions already restarted.' }],
      createdAt: 1_799_000_000_015,
    },
    {
      id: 6,
      kind: 'restart_all',
      sessionId: 'all-sessions',
      sessionTitle: 'All sessions',
      status: 'restartAllPartial',
      title: 'Restarted 1 of 2 sessions',
      notes: [
        { tone: 'error', text: 'sample-session: The terminal pane is busy.' },
        { tone: 'muted', text: '3 excluded' },
      ],
      createdAt: 1_799_000_000_018,
    },
    {
      id: 7,
      kind: 'restart_all',
      sessionId: 'all-sessions',
      sessionTitle: 'All sessions',
      status: 'restartAllFailed',
      error: 'The bulk request could not be completed.',
      createdAt: 1_799_000_000_021,
    },
  ]
  root = createRoot(container)
  const snapshots = actions.map((action) => {
    act(() => {
      root?.render(<AsyncActionItem action={action} form="row" />)
    })
    return {
      title: container.querySelector('strong')?.textContent ?? null,
      details: Array.from(
        container.querySelectorAll('.async-action-item-content > span'),
        (element) => element.textContent,
      ),
    }
  })

  expect(snapshots).toEqual([
    {
      title: '1 session restarts when idle',
      details: ['2 idle sessions already restarted.'],
    },
    {
      title: 'Restarted 1 of 2 sessions',
      details: ['sample-session: The terminal pane is busy.', '3 excluded'],
    },
    {
      title: 'Could not restart sessions',
      details: ['The bulk request could not be completed.'],
    },
  ])
})

it.each([
  {
    name: 'restart_all',
    kind: 'restart_all' as const,
    status: 'restartAllPartial' as const,
  },
  {
    name: 'cancel_all_restarts',
    kind: 'cancel_all_restarts' as const,
    status: 'cancelAllRestartsPartial' as const,
  },
])('does not offer retry for partial $name actions', ({ kind, status }) => {
  const action: AsyncAction = {
    id: 8,
    kind,
    sessionId: 'all-sessions',
    sessionTitle: 'All sessions',
    status,
    error: 'example-session: The request failed.',
    retryable: false,
    createdAt: 1_799_000_000_024,
  }
  root = createRoot(container)
  act(() => {
    root?.render(<AsyncActionItem action={action} form="toast" />)
  })

  const snapshot = () => ({
    buttons: Array.from(
      container.querySelectorAll('.async-action-controls button'),
      (button) => button.textContent,
    ),
    error: container.querySelector('.async-action-error')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    buttons: [],
    error: 'example-session: The request failed.',
  })
})

it.each([
  {
    name: 'engine_and_repo',
    engine: 'claude' as const,
    repo: '/example/service',
    expected: 'Starting Claude Code in /example/service…',
  },
  {
    name: 'missing_engine',
    repo: '/example/service',
    expected: 'Starting session in /example/service…',
  },
  {
    name: 'missing_repo',
    engine: 'codex' as const,
    expected: 'Starting Codex…',
  },
])('formats the launch line with $name', ({ engine, repo, expected }) => {
  const action: AsyncAction = {
    id: 4,
    kind: 'launch',
    sessionId: 'example-launch-session',
    sessionTitle: 'Review the example request',
    status: 'launching',
    ...(engine === undefined ? {} : { engine }),
    ...(repo === undefined ? {} : { repo }),
    createdAt: 1_799_000_000_009,
  }
  root = createRoot(container)
  act(() => {
    root?.render(<AsyncActionItem action={action} form="line" />)
  })

  const snapshot = () => ({
    role: container.querySelector('[role="status"]')?.getAttribute('role'),
    line: container.querySelector('.async-action-item-content strong')
      ?.textContent,
  })
  expect(snapshot()).toEqual({ role: 'status', line: expected })
})

const commentResult = {
  did: 'Posted comment on',
  reference: 'sample-org/example-service#412',
  url: 'https://github.com/sample-org/example-service/issues/412#issuecomment-345',
}

const linkWithoutTitle = {
  text: 'Posted comment on sample-org/example-service#412',
  icon: 'GitHub',
}

const linkWithTitle = {
  text: 'Posted comment on sample-org/example-service#412 Delivery stops',
  icon: 'Open',
}

it.each([
  {
    name: 'the item in the toast',
    form: 'toast' as const,
    lookup: 'found' as const,
    expected: linkWithTitle,
  },
  {
    name: 'the item in Activity',
    form: 'row' as const,
    lookup: 'found' as const,
    expected: linkWithTitle,
  },
  {
    name: 'the item in the conversation line',
    form: 'line' as const,
    lookup: 'found' as const,
    expected: linkWithTitle,
  },
  {
    name: 'an item being loaded',
    form: 'toast' as const,
    lookup: 'loading' as const,
    expected: linkWithoutTitle,
  },
  {
    name: 'an item that failed to load',
    form: 'toast' as const,
    lookup: 'failed' as const,
    expected: linkWithoutTitle,
  },
  {
    name: 'an item that was not found',
    form: 'toast' as const,
    lookup: 'missing' as const,
    expected: linkWithoutTitle,
  },
  {
    name: 'an item with no store',
    form: 'toast' as const,
    lookup: null,
    expected: linkWithoutTitle,
  },
])('links a result to $name', ({ form, lookup, expected }) => {
  const stores = createReferencedItemStores()
  const requests: (readonly string[])[] = []
  const entry =
    lookup === 'found'
      ? {
          status: lookup,
          value: {
            reference: commentResult.reference,
            title: 'Delivery stops',
            kind: 'issue' as const,
            state: 'open' as const,
          },
        }
      : lookup === null
        ? undefined
        : { status: lookup }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ReferencedItemsContext.Provider
        value={
          lookup === null
            ? null
            : {
                ...stores,
                github: {
                  ...stores.github,
                  get: () => entry,
                  request: (references) => requests.push(references),
                },
              }
        }
      >
        <AsyncActionItem
          action={{
            id: 8,
            kind: 'review_document',
            sessionId: 'example-review-session',
            sessionTitle: 'Review the notification route',
            status: 'reviewDocumentActionSucceeded',
            reviewDocumentAction: 'Post comment',
            result: commentResult,
            createdAt: 1_799_000_000_024,
          }}
          form={form}
        />
      </ReferencedItemsContext.Provider>,
    )
  })

  const snapshot = () => {
    const link = container.querySelector('a')
    return {
      text: container.querySelector('strong')?.textContent,
      icon: link?.querySelector('svg')?.getAttribute('aria-label'),
      href: link?.getAttribute('href'),
      target: link?.getAttribute('target'),
      rel: link?.getAttribute('rel'),
      requests,
    }
  }
  expect(snapshot()).toEqual({
    ...expected,
    href: commentResult.url,
    target: '_blank',
    rel: 'noopener noreferrer',
    requests: lookup === null ? [] : [[commentResult.reference]],
  })
})
