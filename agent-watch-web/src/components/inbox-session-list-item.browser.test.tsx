import '#index.css'

import { act, useEffect } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  type AsyncActionOutcome,
  useAsyncActionStarter,
} from '#async-action-feedback'
import type { InboxItem } from '#inbox-items'
import { InboxSessionListItem } from '#inbox-session-list-item'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Review the sample service changes',
  preview: 'Review the changes before the next release.',
  elapsedSeconds: 120,
  unread: true,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

let container: HTMLDivElement
let root: Root | null = null

function renderRow(defaultSwiped = false) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <InboxSessionListItem
        session={session}
        selectedId={session.id}
        onSelect={() => undefined}
        isMobile
        onLater={() => undefined}
        onCloseSession={() => undefined}
        onOpenActions={() => undefined}
        defaultSwiped={defaultSwiped}
      />,
    )
  })
}

function snapshot() {
  const actions = container.querySelector('.inbox-row-swipe-actions')
  const actionLabels = Array.from(
    actions?.querySelectorAll('button') ?? [],
    (button) => button.getAttribute('aria-label'),
  )
  return {
    selected: container
      .querySelector('.session-row')
      ?.classList.contains('is-selected'),
    actionsContainerPresent: actions !== null,
    actionsVisible: actionLabels.length > 0,
    actionLabels,
    actionsClipPath:
      actions instanceof HTMLElement ? actions.style.clipPath : null,
    actionsTransitionProperty:
      actions === null
        ? null
        : window.getComputedStyle(actions).transitionProperty,
    actionsTransitionDuration:
      actions === null
        ? null
        : window.getComputedStyle(actions).transitionDuration,
    actionsHiddenFromAccessibility:
      actions?.getAttribute('aria-hidden') ?? null,
  }
}

function dispatchPointer(
  target: Element,
  type: 'pointerdown' | 'pointermove' | 'pointerup',
  clientX: number,
) {
  target.dispatchEvent(
    new PointerEvent(type, {
      bubbles: true,
      button: 0,
      clientX,
      clientY: 0,
      pointerId: 1,
      pointerType: 'touch',
      isPrimary: true,
    }),
  )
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
  vi.unstubAllGlobals()
})

it('offers Close on the item row of a finished session', () => {
  const done: Session = { ...session, category: 'done' }
  root = createRoot(container)
  act(() => {
    root?.render(
      <InboxSessionListItem
        session={done}
        item={{
          key: 'sample-item',
          session: done,
          waiting: {
            kind: 'Merge',
            since: '2030-01-01T00:00:00Z',
            title: 'PR #12 Limit the retries',
          },
        }}
        selectedId={null}
        onSelect={() => undefined}
        isMobile
        onCloseSession={() => undefined}
        defaultSwiped
      />,
    )
  })

  expect(snapshot().actionLabels).toEqual([
    'Close: Review the sample service changes',
  ])
})

it('hides swipe actions from a selected phone row at rest', () => {
  renderRow()

  expect(snapshot()).toEqual({
    selected: true,
    actionsContainerPresent: true,
    actionsVisible: false,
    actionLabels: [],
    actionsClipPath: 'inset(0px 0px 0px 176px)',
    actionsTransitionProperty: 'clip-path',
    actionsTransitionDuration: '0.16s',
    actionsHiddenFromAccessibility: 'true',
  })
})

it('reveals swipe actions while dragging and keeps them after release', () => {
  renderRow()
  const row = container.querySelector('.session-row')
  if (row === null) throw new Error('The selected session row is missing')

  const states = [snapshot()]
  act(() => {
    dispatchPointer(row, 'pointerdown', 100)
  })
  act(() => {
    dispatchPointer(row, 'pointermove', 40)
  })
  states.push(snapshot())
  act(() => {
    dispatchPointer(row, 'pointerup', 30)
  })
  states.push(snapshot())

  expect(states).toEqual([
    {
      selected: true,
      actionsContainerPresent: true,
      actionsVisible: false,
      actionLabels: [],
      actionsClipPath: 'inset(0px 0px 0px 176px)',
      actionsTransitionProperty: 'clip-path',
      actionsTransitionDuration: '0.16s',
      actionsHiddenFromAccessibility: 'true',
    },
    {
      selected: true,
      actionsContainerPresent: true,
      actionsVisible: true,
      actionLabels: [
        'Later: Review the sample service changes',
        'Close: Review the sample service changes',
      ],
      actionsClipPath: 'inset(0px 0px 0px 116px)',
      actionsTransitionProperty: 'clip-path',
      actionsTransitionDuration: '0.16s',
      actionsHiddenFromAccessibility: 'true',
    },
    {
      selected: true,
      actionsContainerPresent: true,
      actionsVisible: true,
      actionLabels: [
        'Later: Review the sample service changes',
        'Close: Review the sample service changes',
      ],
      actionsClipPath: 'inset(0px)',
      actionsTransitionProperty: 'clip-path',
      actionsTransitionDuration: '0.16s',
      actionsHiddenFromAccessibility: 'false',
    },
  ])
})

it.each([
  { label: 'Later', action: 'later' },
  { label: 'Close', action: 'close' },
])(
  'runs the $action callback after the row is fully swiped',
  ({ label, action }) => {
    const calls: string[] = []
    root = createRoot(container)
    act(() => {
      root?.render(
        <InboxSessionListItem
          session={session}
          selectedId={session.id}
          onSelect={() => undefined}
          isMobile
          onLater={() => {
            calls.push('later')
          }}
          onCloseSession={() => {
            calls.push('close')
          }}
          defaultSwiped
        />,
      )
    })
    const button = container.querySelector<HTMLButtonElement>(
      `.inbox-row-swipe-actions button[aria-label="${label}: ${session.title}"]`,
    )
    if (button === null) throw new Error(`The ${label} action is missing`)

    act(() => {
      button.click()
    })

    expect(calls).toEqual([action])
  },
)

const item: InboxItem = {
  key: 'sample-item',
  session,
  waiting: {
    kind: 'Review',
    since: '2030-01-01T10:00:00.000Z',
    title: 'Check the sample service changes',
  },
}

function StartCloseAction({
  kind,
  run,
}: {
  kind: 'close' | 'discard'
  run: () => Promise<AsyncActionOutcome>
}) {
  const start = useAsyncActionStarter(() => undefined)

  useEffect(() => {
    start({ kind, sessionId: session.id, sessionTitle: session.title, run })
  }, [kind, run, start])

  return null
}

async function renderItemRow(
  kind: 'close' | 'discard',
  run: () => Promise<AsyncActionOutcome>,
  selected = false,
) {
  root = createRoot(container)
  await act(async () => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <StartCloseAction kind={kind} run={run} />
        <InboxSessionListItem
          session={session}
          item={item}
          rowGroupId={item.key}
          selectedGroupId={item.key}
          selectedId={selected ? session.id : null}
          onSelect={() => undefined}
          isMobile={false}
        />
      </AsyncActionFeedbackProvider>,
    )
    await Promise.resolve()
  })
}

function closeSnapshot() {
  const failure = container.querySelector('.inbox-item-close-failure')
  return {
    closing: container.querySelector('.inbox-item-closing')?.textContent,
    failure: failure?.querySelector('span')?.textContent,
    buttons: Array.from(
      failure?.querySelectorAll('button') ?? [],
      (button) => button.textContent,
    ),
  }
}

it('shows a failed close under the item row and retries it', async () => {
  const run = vi
    .fn<() => Promise<AsyncActionOutcome>>()
    .mockResolvedValueOnce({
      status: 'closeFailed',
      error: 'The worktree is not clean',
      checks: {
        path: '/sample/worktree',
        files: ['notes.txt'],
        changes: [],
        commits: [],
        commitInspectionUnavailable: false,
        branch: 'sample-branch',
        merged: false,
        reason: null,
        processes: [],
        processInspectionUnavailable: false,
        worktrees: [],
      },
    })
    .mockReturnValueOnce(new Promise(() => undefined))
  await renderItemRow('close', run)
  const failed = closeSnapshot()

  await act(async () => {
    container
      .querySelector<HTMLButtonElement>('.inbox-item-close-failure button')
      ?.click()
    await Promise.resolve()
  })

  const snapshot = () => ({
    failed,
    retried: closeSnapshot(),
    runs: run.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    failed: {
      closing: undefined,
      failure:
        'Close failed · Left in the worktree: 1 uncommitted file, branch not merged',
      buttons: ['Retry'],
    },
    retried: { closing: 'Closing…', failure: undefined, buttons: [] },
    runs: 2,
  })
})

it.each<{
  name: string
  kind: 'close' | 'discard'
  outcome: AsyncActionOutcome
  failure: string
  buttons: string[]
}>([
  {
    name: 'the error of a close without checks',
    kind: 'close',
    outcome: { status: 'closeFailed', error: 'The server did not respond' },
    failure: 'Close failed · The server did not respond',
    buttons: ['Retry'],
  },
  {
    name: 'the message of a blocked discard',
    kind: 'discard',
    outcome: {
      status: 'deleteBlocked',
      error: 'blocked',
      message: 'A process is still running',
    },
    failure: 'Close failed · A process is still running',
    buttons: ['Retry'],
  },
  {
    name: 'no retry for a discard whose confirmed changes are stale',
    kind: 'discard',
    outcome: {
      status: 'deleteChanged',
      error: 'changed',
      message: 'The changes were modified',
    },
    failure: 'Close failed · The changes were modified',
    buttons: [],
  },
])('gives $name', async ({ kind, outcome, failure, buttons }) => {
  await renderItemRow(kind, () => Promise.resolve(outcome))

  expect(closeSnapshot()).toEqual({
    closing: undefined,
    failure,
    buttons,
  })
})

it.each([
  {
    name: 'covers the close failure with the selection of the row',
    selected: true,
    background: 'rgb(38, 38, 38)',
  },
  {
    name: 'gives an unselected row with a close failure no background',
    selected: false,
    background: 'rgba(0, 0, 0, 0)',
  },
])('$name', async ({ selected, background }) => {
  await renderItemRow(
    'close',
    () =>
      Promise.resolve({
        status: 'closeFailed',
        error: 'The server did not respond',
      }),
    selected,
  )

  const rowBackground = () => {
    const row = container.querySelector('li')
    return row === null ? null : getComputedStyle(row).backgroundColor
  }
  expect(rowBackground()).toBe(background)
})
