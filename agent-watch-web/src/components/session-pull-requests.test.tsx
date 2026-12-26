import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  useAsyncActionStarter,
} from '#async-action-feedback'
import { LaterMenu } from '#components/later-menu'
import { SessionPullRequestRows } from '#components/session-pull-requests'
import type { PullRequest, Session } from '#types'
import { useInboxFilterShortcut } from '#use-inbox-filter-shortcut'

const pullRequests: PullRequest[] = [
  {
    number: 42,
    state: 'Open',
    owner: 'example-org',
    repo: 'example-repo',
    title: 'Show delivery status',
    url: 'https://github.com/example-org/example-repo/pull/42',
    ciState: 'InProgress',
    isCurrentBranch: true,
  },
  {
    number: 43,
    state: 'Open',
    owner: 'example-org',
    repo: 'example-infra',
    title: 'Add retry settings',
    url: 'https://github.com/example-org/example-infra/pull/43',
    ciState: 'Successful',
    headSha: 'fixture-head-sha',
    isCurrentBranch: false,
  },
  {
    number: 41,
    state: 'Merged',
    owner: 'example-org',
    repo: 'example-repo',
    title: 'Record attempts',
    url: 'https://github.com/example-org/example-repo/pull/41',
    ciState: 'Unknown',
    isCurrentBranch: false,
  },
]

const laterMenuSession: Session = {
  id: 'fixture-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Fixture session',
  preview: null,
  elapsedSeconds: 8,
  unread: false,
  task: null,
  repo: 'example-org/example-repo',
  project: 'example-repo',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

let container: HTMLDivElement
let root: Root | null = null
function ToastDismissContents() {
  const [laterMenuOpen, setLaterMenuOpen] = useState(false)
  const startAsyncAction = useAsyncActionStarter(() => undefined)
  return (
    <>
      <button
        className="start-failed-merge"
        onClick={() => {
          startAsyncAction({
            kind: 'merge',
            sessionId: 'fixture-session',
            sessionTitle: 'Fixture session',
            pullRequestNumber: 42,
            run: () =>
              Promise.resolve({
                status: 'mergeFailed',
                error: 'The pull request head changed.',
              }),
          })
        }}
        type="button"
      >
        Start failed merge
      </button>
      <button
        className="open-later-menu"
        onClick={() => {
          setLaterMenuOpen(true)
        }}
        type="button"
      >
        Open Later menu
      </button>
      {laterMenuOpen ? (
        <LaterMenu
          session={laterMenuSession}
          laterTimes={null}
          laterTimesError
          isSubmitting={false}
          onSelect={() => undefined}
          onBackNow={() => undefined}
          onClose={() => {
            setLaterMenuOpen(false)
          }}
        />
      ) : null}
    </>
  )
}

function ToastDismissHarness() {
  return (
    <AsyncActionFeedbackProvider>
      <ToastDismissContents />
    </AsyncActionFeedbackProvider>
  )
}

function LaterFilterShortcutHarness({
  onOpenFilter,
}: {
  onOpenFilter: () => void
}) {
  const [filterOpen, setFilterOpen] = useState(false)
  const openFilter = () => {
    onOpenFilter()
    setFilterOpen(true)
  }
  useInboxFilterShortcut(filterOpen, openFilter)

  return (
    <>
      {filterOpen ? (
        <div aria-label="Filter inbox" aria-modal="true" role="dialog" />
      ) : null}
      <LaterMenu
        isMobile
        session={laterMenuSession}
        laterTimes={null}
        laterTimesError
        isSubmitting={false}
        onSelect={() => undefined}
        onBackNow={() => undefined}
        onClose={() => undefined}
      />
    </>
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('closes an unrelated menu when a toast receives a pointerdown', async () => {
  act(() => {
    root?.render(<ToastDismissHarness />)
  })
  await act(async () => {
    container.querySelector<HTMLButtonElement>('.start-failed-merge')?.click()
    await Promise.resolve()
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.open-later-menu')?.click()
  })

  const toast = container.querySelector<HTMLElement>(
    '.async-action-toast-stack .async-action-item',
  )
  if (toast === null) throw new Error('Expected a failed merge toast')
  act(() => {
    toast.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
  })

  const snapshot = () => ({
    laterMenuVisible: container.querySelector('.later-menu--mobile') !== null,
    toastVisible:
      container.querySelector(
        '.async-action-toast-stack .async-action-item',
      ) !== null,
  })
  expect(snapshot()).toEqual({ laterMenuVisible: false, toastVisible: true })
})

it('does not open the Inbox filter shortcut while Later is active', () => {
  const onOpenFilter = vi.fn()
  act(() => {
    root?.render(<LaterFilterShortcutHarness onOpenFilter={onOpenFilter} />)
  })
  act(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: '/',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  const snapshot = () => ({
    filterOpenCalls: onOpenFilter.mock.calls,
    dialogs: Array.from(
      container.querySelectorAll<HTMLElement>('[role="dialog"]'),
      (dialog) => dialog.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({
    filterOpenCalls: [],
    dialogs: ['Later'],
  })
})

it.each([
  {
    description: 'the head SHA is missing',
    pullRequest: { headSha: null },
    reason: 'Head SHA unavailable',
  },
  {
    description: 'the branch conflicts with the base',
    pullRequest: {
      headSha: 'fixture-head-sha',
      mergeable: 'CONFLICTING' as const,
    },
    reason: 'Conflicting with base branch',
  },
])(
  'shows the reason without a merge action when $description',
  ({ pullRequest, reason }) => {
    act(() => {
      root?.render(
        <SessionPullRequestRows
          pullRequests={[
            {
              number: 45,
              state: 'Open',
              owner: 'example-org',
              repo: 'example-repository',
              ciState: 'Successful',
              ...pullRequest,
            },
          ]}
          repo="example-org/example-repository"
          isMobile={false}
        />,
      )
    })

    const snapshot = () => ({
      reason: container.querySelector('.session-pr-row-state')?.textContent,
      hasButton: container.querySelector('button') !== null,
    })
    expect(snapshot()).toEqual({ reason, hasButton: false })
  },
)

it('keeps a pull request merged while listed in its place', () => {
  const [running, mergeable] = pullRequests
  if (running === undefined || mergeable === undefined) {
    throw new Error('Expected two pull requests')
  }
  const render = (listed: readonly PullRequest[]) => {
    act(() => {
      root?.render(
        <SessionPullRequestRows
          pullRequests={listed}
          repo="example-org/example-repo"
          isMobile={false}
        />,
      )
    })
  }

  render([running, mergeable])
  render([{ ...running, state: 'Closed' }, mergeable])

  const snapshot = () =>
    Array.from(container.querySelectorAll('li'), (row) => ({
      number: row.querySelector('a')?.textContent,
      mark: row.querySelector('[role="img"]')?.getAttribute('aria-label'),
      state: row.querySelector('.pr-merge-entry, .session-info-row-meta')
        ?.textContent,
    }))
  expect(snapshot()).toEqual([
    {
      number: '#42 Show delivery status',
      mark: 'Closed',
      state: 'Closed',
    },
    { number: '#43 Add retry settings', mark: 'CI passed', state: 'Merge' },
  ])
})

it('lists the info column rows in list order without headings', () => {
  const onMerge = vi.fn<(pullRequest: PullRequest) => void>()
  const [running, mergeable, merged] = pullRequests
  if (
    running === undefined ||
    mergeable === undefined ||
    merged === undefined
  ) {
    throw new Error('Expected three pull requests')
  }
  act(() => {
    root?.render(
      <SessionPullRequestRows
        pullRequests={[merged, mergeable, { ...running, ciState: 'Failed' }]}
        repo="example-org/example-repo"
        isMobile={false}
        onMerge={onMerge}
      />,
    )
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '[aria-label="Merge PR #43 in example-org/example-infra"]',
      )
      ?.click()
  })

  const snapshot = () => ({
    headings: container.querySelectorAll('h3').length,
    rows: Array.from(container.querySelectorAll('li'), (row) => ({
      link: row.querySelector('a')?.title,
      ci: row.querySelector('[role="img"]')?.getAttribute('aria-label'),
      state: row.querySelector('.pr-merge-entry, .session-info-row-meta')
        ?.textContent,
    })),
    onMerge: onMerge.mock.calls,
  })
  expect(snapshot()).toEqual({
    headings: 0,
    rows: [
      {
        link: 'example-org/example-repo #42 Show delivery status',
        ci: 'CI failed',
        state: 'CI failing',
      },
      {
        link: 'example-org/example-infra #43 Add retry settings',
        ci: 'CI passed',
        state: 'Merge',
      },
    ],
    onMerge: [[mergeable]],
  })
})

it.each([
  {
    description: 'a merge in progress',
    status: 'merging' as const,
    expected: {
      ciLabel: 'CI passed',
      states: ['Merging…'],
      buttons: [{ label: 'Merging… PR #43', disabled: true }],
      retried: [],
    },
  },
  {
    description: 'a failed merge',
    status: 'mergeFailed' as const,
    expected: {
      ciLabel: 'CI passed',
      states: ['Merge failed', 'Retry'],
      buttons: [{ label: 'Retry merging PR #43', disabled: false }],
      retried: [43],
    },
  },
  {
    description: 'a merge from here',
    status: 'merged' as const,
    expected: {
      ciLabel: 'Merged',
      states: ['✓ Merged'],
      buttons: [],
      retried: [],
    },
  },
  {
    description: 'an already-completed merge',
    status: 'alreadyMerged' as const,
    expected: {
      ciLabel: 'Merged',
      states: ['✓ Already merged'],
      buttons: [],
      retried: [],
    },
  },
])('shows $description in the session info row', ({ status, expected }) => {
  const retried: number[] = []
  act(() => {
    root?.render(
      <SessionPullRequestRows
        pullRequests={pullRequests.filter(({ number }) => number === 43)}
        repo="example-org/example-repo"
        isMobile
        mergeStatus={() => status}
        onRetryMerge={({ number }) => {
          retried.push(number)
        }}
      />,
    )
  })
  const buttons = Array.from(
    container.querySelectorAll<HTMLButtonElement>('.session-pr-rows button'),
  )
  const rendered = {
    ciLabel: container
      .querySelector('.session-pr-ci-dot')
      ?.getAttribute('aria-label'),
    states: Array.from(
      container.querySelectorAll('.session-pr-row-state'),
      (state) => state.textContent.trim(),
    ),
    buttons: buttons.map((button) => ({
      label: button.getAttribute('aria-label'),
      disabled: button.disabled,
    })),
  }

  act(() => {
    for (const button of buttons) button.click()
  })

  const snapshot = () => ({ ...rendered, retried })
  expect(snapshot()).toEqual(expected)
})
