import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ChildCritReviews } from '#components/child-crit-reviews'
import { sessionWaitingForCritReview } from '#components/child-crit-reviews-fixtures.test'
import {
  createSessionElapsedStore,
  SessionElapsedStoreProvider,
} from '#components/session-elapsed-context'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null
const onSelectSession = vi.fn<(id: string) => void>()
const viewedFrom = vi.hoisted(() => ({ hostname: null as string | null }))

// The test browser cannot load the page from another host.
vi.mock('#components/web-ui-target-url', async (importOriginal) => {
  const original =
    await importOriginal<typeof import('#components/web-ui-target-url')>()
  const webUiTargetUrl: typeof original.webUiTargetUrl = (target, hostname) =>
    original.webUiTargetUrl(target, viewedFrom.hostname ?? hostname)
  return { ...original, webUiTargetUrl }
})

const first = sessionWaitingForCritReview('fixture-first', {
  title: 'First sample',
  elapsedSeconds: 300,
})
const second = sessionWaitingForCritReview('fixture-second', {
  title: 'Second sample',
  elapsedSeconds: 200,
})
const third = sessionWaitingForCritReview('fixture-third', {
  title: 'Third sample',
  elapsedSeconds: 100,
})

const finished = (session: Session): Session => ({
  ...session,
  isWaitingForCritReview: false,
})

function render(
  props: Partial<ComponentProps<typeof ChildCritReviews>> = {},
  store = createSessionElapsedStore(),
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <SessionElapsedStoreProvider store={store}>
        <ChildCritReviews
          sessionId="fixture-parent"
          sessions={[first, second, third]}
          isMobile={false}
          onSelectSession={onSelectSession}
          {...props}
        />
      </SessionElapsedStoreProvider>,
    )
  })
}

function requireElement<T extends Element>(element: T | null | undefined): T {
  if (element === null || element === undefined) {
    throw new Error('Expected element was not rendered')
  }
  return element
}

async function click(selector: string, index = 0) {
  const element = requireElement(document.querySelectorAll(selector)[index])
  await act(async () => {
    await userEvent.click(element)
  })
}

function lineParts() {
  const line = document.querySelector('.child-crit-reviews-line')
  return line === null
    ? null
    : Array.from(line.children, (part) => part.textContent)
}

function listItems() {
  return Array.from(
    document.querySelectorAll('.child-crit-review'),
    (item) => ({
      row: item.querySelector('button')?.textContent,
      body: item.querySelector('.child-crit-review-body')?.textContent ?? null,
    }),
  )
}

const closedRow = (title: string) => ({
  row: `Reviewcrit のレビューFrom ${title}▸`,
  body: null,
})

const openRow = (title: string, waited: string) => ({
  row: 'Reviewcrit のレビュー▾',
  body: `From ${title} ↗${waited}前から待っています。Review in crit →`,
})

function screenState() {
  return {
    lineExpanded:
      document
        .querySelector('.child-crit-reviews-line')
        ?.getAttribute('aria-expanded') ?? null,
    list:
      document
        .querySelector('[role="region"], .child-crit-reviews-sheet')
        ?.getAttribute('aria-label') ?? null,
    review:
      document
        .querySelector('.web-ui-pane.is-fullscreen iframe')
        ?.getAttribute('src') ?? null,
  }
}

function escapeOutcome(received: readonly string[]) {
  const active = requireElement(document.activeElement)
  return {
    listOpen: document.querySelector('[role="region"]') !== null,
    received,
    focused: active.matches('.child-crit-reviews-line')
      ? 'line'
      : active.getAttribute('aria-label'),
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  onSelectSession.mockClear()
  container = document.createElement('div')
  // The desktop list opens upwards from the line.
  container.style.cssText =
    'display:flex;flex-direction:column;justify-content:flex-end;height:600px'
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  viewedFrom.hostname = null
  vi.unstubAllGlobals()
})

it.each([
  {
    name: 'a waiting grandchild',
    sessions: [
      sessionWaitingForCritReview('fixture-grandchild', {
        ancestorSessionIds: ['fixture-parent', 'fixture-child'],
      }),
    ],
    expected: ['', 'Review', 'crit のレビュー', '▴'],
  },
  {
    name: 'several waiting descendants',
    sessions: [first, second, third],
    expected: ['', '3 waiting for you', '3 reviews', '▴'],
  },
  {
    name: 'no waiting descendant',
    sessions: [
      sessionWaitingForCritReview('fixture-parent', {
        ancestorSessionIds: [],
      }),
      sessionWaitingForCritReview('fixture-unrelated', {
        ancestorSessionIds: ['fixture-other'],
      }),
      finished(first),
      sessionWaitingForCritReview('fixture-no-review-page', { webUis: [] }),
    ],
    expected: null,
  },
])('shows the line for $name', ({ sessions, expected }) => {
  render({ sessions })

  expect(lineParts()).toEqual(expected)
})

it('shows nothing when hidden', () => {
  render({ hidden: true, defaultOpen: true })

  expect(container.innerHTML).toBe('')
})

it.each([
  { elapsedSeconds: 30, waited: '1 分' },
  { elapsedSeconds: 240, waited: '4 分' },
  { elapsedSeconds: 3_599, waited: '59 分' },
  { elapsedSeconds: 3_600, waited: '1 時間' },
  { elapsedSeconds: 7_300, waited: '2 時間' },
])(
  'describes $elapsedSeconds seconds of waiting as $waited',
  ({ elapsedSeconds, waited }) => {
    render({
      defaultOpen: true,
      sessions: [{ ...first, elapsedSeconds }],
    })

    expect(listItems()).toEqual([openRow('First sample', waited)])
  },
)

it('orders by the time waited since each session was received', () => {
  const store = createSessionElapsedStore()
  const receivedAt = Date.now()
  store.setStartedAt(first.id, receivedAt)
  store.setStartedAt(second.id, receivedAt - 200_000)

  render(
    {
      defaultOpen: true,
      sessions: [
        { ...first, elapsedSeconds: 100 },
        { ...second, elapsedSeconds: 50 },
      ],
    },
    store,
  )

  expect(listItems()).toEqual([
    openRow('Second sample', '4 分'),
    closedRow('First sample'),
  ])
})

it('keeps one item open and opens the next one when a review finishes', async () => {
  render({ defaultOpen: true })
  const states = [listItems()]

  await click('.child-crit-review > button', 1)
  states.push(listItems())
  render({ defaultOpen: true, sessions: [first, finished(second), third] })
  states.push(listItems())
  render({ defaultOpen: true, sessions: [first, finished(second)] })
  states.push(listItems())

  expect(states).toEqual([
    [
      openRow('First sample', '5 分'),
      closedRow('Second sample'),
      closedRow('Third sample'),
    ],
    [
      closedRow('First sample'),
      openRow('Second sample', '3 分'),
      closedRow('Third sample'),
    ],
    [closedRow('First sample'), openRow('Third sample', '1 分')],
    [openRow('First sample', '5 分')],
  ])
})

it('starts again from the longest waiting item when reopened', async () => {
  render()

  await click('.child-crit-reviews-line')
  await click('.child-crit-review > button', 2)
  await click('.child-crit-reviews-line')
  await click('.child-crit-reviews-line')

  expect(listItems()).toEqual([
    openRow('First sample', '5 分'),
    closedRow('Second sample'),
    closedRow('Third sample'),
  ])
})

it('does not reopen by itself after the last review finishes', () => {
  render({ defaultOpen: true, sessions: [first] })
  render({ defaultOpen: true, sessions: [finished(first)] })
  const states = [screenState()]
  render({ defaultOpen: true, sessions: [first] })
  states.push(screenState())

  expect(states).toEqual([
    { lineExpanded: null, list: null, review: null },
    { lineExpanded: 'false', list: null, review: null },
  ])
})

it('moves to the child conversation from the From link', async () => {
  render({ defaultOpen: true })

  await click('.child-crit-review-body > a')

  expect(onSelectSession.mock.calls).toEqual([['fixture-first']])
})

it.each(['Exit crit fullscreen', 'Close web UI'])(
  'opens the child review fullscreen and returns with "%s"',
  async (leave) => {
    render({
      defaultOpen: true,
      // The parent's own review must not be listed.
      sessions: [
        sessionWaitingForCritReview('fixture-parent', {
          ancestorSessionIds: [],
        }),
        first,
      ],
    })

    await click('.child-crit-review-open')
    const states = [screenState()]
    await click(`button[aria-label="${leave}"]`)
    states.push(screenState())

    const open = { lineExpanded: 'true', list: '1 waiting for you' }
    expect(states).toEqual([
      {
        ...open,
        review: `http://${location.hostname}:4100/fixture-first`,
      },
      { ...open, review: null },
    ])
  },
)

it('opens the exposed review page from another machine', async () => {
  viewedFrom.hostname = 'watch.example.test'
  render({ defaultOpen: true, sessions: [first] })

  await click('.child-crit-review-open')

  expect(screenState()).toEqual({
    lineExpanded: 'true',
    list: '1 waiting for you',
    review: 'https://crit.example/fixture-first',
  })
})

it('gives the fullscreen review controls the app hover color', async () => {
  container.className = 'agent-watch-shell'
  render({ defaultOpen: true, sessions: [first] })
  await click('.child-crit-review-open')
  const close = requireElement(
    document.querySelector('button[aria-label="Close web UI"]'),
  )

  await userEvent.hover(close)

  expect(getComputedStyle(close).color).toBe('rgb(212, 212, 216)')
})

it('draws the phone close icon 20px wide', () => {
  render({ isMobile: true, defaultOpen: true, sessions: [first] })

  const icon = requireElement(
    document.querySelector('.child-crit-reviews-close svg'),
  )

  expect(icon.getBoundingClientRect().width).toBe(20)
})

it('replaces the phone sheet with the review and brings it back', async () => {
  render({ isMobile: true, sessions: [first] })
  const states = [screenState()]

  await click('.child-crit-reviews-line')
  states.push(screenState())
  await click('.child-crit-review-open')
  states.push(screenState())
  await click('button[aria-label="Close web UI"]')
  states.push(screenState())
  await click('button[aria-label="Close"]')
  states.push(screenState())

  const closed = { lineExpanded: 'false', list: null, review: null }
  const open = {
    lineExpanded: 'true',
    list: '1 waiting for you',
    review: null,
  }
  expect(states).toEqual([
    closed,
    open,
    {
      lineExpanded: 'true',
      list: null,
      review: `http://${location.hostname}:4100/fixture-first`,
    },
    open,
    closed,
  ])
})

it.each([
  {
    name: 'closes the list and keeps it from the composer',
    target: 'textarea',
    isComposing: false,
    expected: { listOpen: false, received: [], focused: 'composer' },
  },
  {
    name: 'returns focus to the line from inside the list',
    target: '.child-crit-review > button',
    isComposing: false,
    expected: { listOpen: false, received: [], focused: 'line' },
  },
  {
    name: 'leaves a dialog above the list to handle it',
    target: '[role="dialog"] button',
    isComposing: false,
    expected: { listOpen: true, received: ['dialog'], focused: 'dialog' },
  },
  {
    name: 'leaves the list open while an IME composes',
    target: 'textarea',
    isComposing: true,
    expected: { listOpen: true, received: ['composer'], focused: 'composer' },
  },
])('Escape $name', ({ target, isComposing, expected }) => {
  const received: string[] = []
  root = createRoot(container)
  act(() => {
    root?.render(
      <>
        <ChildCritReviews
          sessionId="fixture-parent"
          sessions={[first]}
          isMobile={false}
          defaultOpen
          onSelectSession={onSelectSession}
        />
        <textarea
          aria-label="composer"
          onKeyDown={() => received.push('composer')}
        />
        <div role="dialog" onKeyDown={() => received.push('dialog')}>
          <button type="button" aria-label="dialog">
            Action
          </button>
        </div>
      </>,
    )
  })
  const element = requireElement(document.querySelector<HTMLElement>(target))
  element.focus()

  // userEvent cannot type while an IME composes.
  act(() => {
    element.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        isComposing,
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  expect(escapeOutcome(received)).toEqual(expected)
})
