import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { PendingCards } from '#components/pending-cards'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import { pendingCardKey } from '#components/pending-cards-model'
import type { PendingCard } from '#types'

const session = sessionWaitingForCritReview('sample-parent', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
})
const childReview = sessionWaitingForCritReview('sample-child', {
  ancestorSessionIds: [session.id],
})

function todo(seq: number, options?: { folded?: boolean }) {
  return sampleTodo(session, seq, options)
}

const proposal: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: {
    type: 'proposal',
    seq: 1,
    title: 'Sample proposal',
    summary: 'Select one sample option.',
    options: [
      {
        label: 'First option',
        description: 'The first sample choice.',
        pros: [],
        cons: [],
        recommended: true,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    createdAt: '2026-01-01T00:00:00Z',
    comment: null,
  },
}

let container: HTMLDivElement
let root: Root | null = null

function render(
  overrides: Partial<ComponentProps<typeof PendingCards>> &
    Pick<ComponentProps<typeof PendingCards>, 'cards'>,
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <>
        <textarea aria-label="Reply" />
        <PendingCards
          session={session}
          sessions={[]}
          isMobile={false}
          actions={null}
          actionsReady
          onOpenChange={() => undefined}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
          onCardEditingChange={() => undefined}
          {...overrides}
        />
      </>,
    )
  })
}

// Stands for leaving the conversation and coming back to it.
function remount(props: Parameters<typeof render>[0]) {
  act(() => {
    root?.unmount()
  })
  root = null
  render(props)
}

function visibleInList(selector: string) {
  return Array.from(
    document.querySelectorAll(`.pending-cards-list ${selector}`),
  ).filter((element) => element.checkVisibility())
}

function shown() {
  return {
    line: Array.from(
      document.querySelector('.pending-cards-line')?.children ?? [],
      (part) => part.textContent,
    ).join('|'),
    rows: visibleInList('.pending-card-row-heading > strong').map(
      (title) => title.textContent,
    ),
    opened: visibleInList('.pending-card-body').length,
  }
}

async function click(selector: string) {
  const element = document.querySelector(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  await act(async () => {
    await userEvent.click(element)
  })
}

function replyField() {
  const field = document.querySelector('textarea')
  if (field === null) throw new Error('Missing the reply field')
  return field
}

function shownWithFocus(target: Element | null) {
  return { ...shown(), focused: document.activeElement === target }
}

function replyState() {
  return { ...shownWithFocus(replyField()), value: replyField().value }
}

function listBox() {
  const list = document.querySelector('.pending-cards-list')
  if (list === null) throw new Error('Missing the list')
  return {
    position: getComputedStyle(list).position,
    height: Math.round(list.getBoundingClientRect().height),
    scrolls: list.scrollHeight > list.clientHeight,
  }
}

const two = [todo(1), todo(2)]
const rowsOnly = {
  line: '|2 waiting for you|2 to-dos|Hide ▾',
  rows: ['Sample to-do 1', 'Sample to-do 2'],
  opened: 0,
}
const foldedAway = {
  line: '|2 waiting for you|2 to-dos|Show ▴',
  rows: [],
  opened: 0,
}
const opened = { ...rowsOnly, opened: 1 }
const laterFolded = {
  line: '|To-do · later|Sample to-do 1|Show ▴',
  rows: [],
  opened: 0,
}
const laterRows = {
  line: '|1 for later||Hide ▾',
  rows: ['Sample to-do 1'],
  opened: 0,
}

beforeEach(() => {
  container = document.createElement('div')
  container.style.paddingTop = 'calc(100dvh - 160px)'
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
  window.localStorage.clear()
  vi.restoreAllMocks()
})

it.each([
  {
    name: 'one waiting item as a count',
    cards: [todo(1)],
    expected: {
      line: '|1 waiting for you|1 to-do|Hide ▾',
      rows: ['Sample to-do 1'],
      opened: 0,
    },
  },
  {
    name: 'no rows for later items alone',
    cards: [todo(1, { folded: true })],
    expected: laterFolded,
  },
])('shows $name at first', ({ cards, expected }) => {
  render({ cards })

  expect(shown()).toEqual(expected)
})

it('counts each kind of waiting item on the line', () => {
  render({ cards: [proposal, todo(1)], sessions: [childReview] })

  expect(shown()).toEqual({
    line: '|3 waiting for you|1 proposal · 1 to-do · 1 review|Hide ▾',
    rows: ['Sample proposal', 'Sample to-do 1', 'crit のレビュー'],
    opened: 0,
  })
})

it('lists and folds the rows from the line when only later items wait', async () => {
  render({ cards: [todo(1, { folded: true })] })
  const states = []
  for (let press = 0; press < 2; press++) {
    await click('.pending-cards-line')
    states.push(shown())
  }

  expect(states).toEqual([laterRows, laterFolded])
})

it('forgets that later items were shown after leaving the conversation', async () => {
  const cards = [todo(1, { folded: true })]
  render({ cards })
  await click('.pending-cards-line')
  remount({ cards })

  expect(shown()).toEqual(laterFolded)
})

it('folds once answering leaves only later items', () => {
  render({ cards: [todo(1), todo(2, { folded: true })], defaultOpen: true })
  render({ cards: [todo(2, { folded: true })], defaultOpen: true })

  expect(shown()).toEqual({
    line: '|To-do · later|Sample to-do 2|Show ▴',
    rows: [],
    opened: 0,
  })
})

// The last waiting answer is in flight beside a later item.
const oneEach = [todo(1), todo(2, { folded: true })]
const answering = [pendingCardKey(session.id, 'todo', 1)]

it('finds the row still open when the last waiting answer fails', async () => {
  render({ cards: oneEach })
  await click('.pending-card-row-trigger')
  render({ cards: oneEach, pendingCardOperationKeys: answering })
  render({ cards: oneEach, pendingCardOperationKeys: [] })

  expect(shown()).toEqual({
    line: '|1 waiting for you|1 to-do|· 1 later|Hide ▾',
    rows: ['Sample to-do 1', 'Sample to-do 2'],
    opened: 1,
  })
})

it('lists later items on request while the last waiting answer is in flight', async () => {
  render({ cards: oneEach, pendingCardOperationKeys: answering })
  await click('.pending-cards-line')

  expect(shown()).toEqual({
    line: '|1 for later||Hide ▾',
    rows: ['Sample to-do 2'],
    opened: 0,
  })
})

it('names a single item on the line once folded', async () => {
  render({ cards: [todo(1)] })
  await click('.pending-cards-line')

  expect(shown()).toEqual({
    line: '|To-do|Sample to-do 1|Show ▴',
    rows: [],
    opened: 0,
  })
})

it('moves between the rows, the folded line, and an opened row', async () => {
  render({ cards: two })
  const states = [shown()]
  for (const selector of [
    '.pending-cards-line',
    '.pending-cards-line',
    '.pending-card-row-trigger',
    '.pending-cards-line',
    '.pending-cards-line',
    '.pending-card-row-trigger',
    '.pending-card-row-trigger',
    '.pending-card-row-trigger',
  ]) {
    await click(selector)
    states.push(shown())
  }
  await act(async () => {
    await userEvent.keyboard('{Escape}')
  })
  states.push(shown())

  expect(states).toEqual([
    rowsOnly,
    foldedAway,
    rowsOnly,
    opened,
    foldedAway,
    rowsOnly,
    opened,
    rowsOnly,
    opened,
    rowsOnly,
  ])
})

it('keeps the focus on the row that opens and closes', async () => {
  render({ cards: two })
  const row = document.querySelector<HTMLButtonElement>(
    '.pending-card-row-trigger',
  )
  row?.focus()
  const states = []
  for (let press = 0; press < 2; press++) {
    await act(async () => {
      await userEvent.keyboard('{Enter}')
    })
    states.push(shownWithFocus(row))
  }

  expect(states).toEqual([
    { ...opened, focused: true },
    { ...rowsOnly, focused: true },
  ])
})

it.each([
  { name: 'the same items', cards: two, expected: foldedAway },
  {
    name: 'fewer items',
    cards: [todo(1)],
    expected: {
      line: '|To-do|Sample to-do 1|Show ▴',
      rows: [],
      opened: 0,
    },
  },
  {
    name: 'a new item',
    cards: [...two, todo(3)],
    expected: {
      line: '|3 waiting for you|3 to-dos|Hide ▾',
      rows: ['Sample to-do 1', 'Sample to-do 2', 'Sample to-do 3'],
      opened: 0,
    },
  },
])(
  'remembers the fold when coming back to $name',
  async ({ cards, expected }) => {
    render({ cards: two })
    await click('.pending-cards-line')
    remount({ cards: [] })
    remount({ cards })

    expect(shown()).toEqual(expected)
  },
)

it('keeps the rows after the item that brought them back is gone', async () => {
  render({ cards: two })
  await click('.pending-cards-line')
  render({ cards: [...two, todo(3)] })
  render({ cards: two })

  expect(shown()).toEqual(rowsOnly)
})

const foldedReview = {
  line: `|Review|crit のレビュー|From ${childReview.title}|Show ▴`,
  rows: [],
  opened: 0,
}

// A review was asked for `elapsedSeconds` before now, so a smaller number than
// the minute spent away means that it was asked for again in the meantime.
it.each([
  {
    name: 'stays folded for the review request it was folded on',
    elapsedSeconds: childReview.elapsedSeconds + 60,
    expected: foldedReview,
  },
  {
    name: 'stays folded for a request that seems a little newer than the fold',
    elapsedSeconds: 58,
    expected: foldedReview,
  },
  {
    name: 'lists a review that was asked for again while away',
    elapsedSeconds: 10,
    expected: {
      line: '|1 waiting for you|1 review|Hide ▾',
      rows: ['crit のレビュー'],
      opened: 0,
    },
  },
])('$name', async ({ elapsedSeconds, expected }) => {
  let now = Date.UTC(2026, 0, 1)
  vi.spyOn(Date, 'now').mockImplementation(() => now)
  render({ cards: [], sessions: [childReview] })
  await click('.pending-cards-line')
  remount({ cards: [] })
  now += 60_000
  remount({ cards: [], sessions: [{ ...childReview, elapsedSeconds }] })

  expect(shown()).toEqual(expected)
})

it('folds the rows again after a folded item opened on request is closed', async () => {
  render({ cards: two })
  await click('.pending-cards-line')
  render({
    cards: two,
    requestedKey: pendingCardKey(session.id, 'todo', 1),
  })
  const states = [shown()]
  await click('.pending-cards-line')
  states.push(shown())

  expect(states).toEqual([opened, foldedAway])
})

it('lists later items to open the requested one', () => {
  render({
    cards: [todo(1, { folded: true })],
    requestedKey: pendingCardKey(session.id, 'todo', 1),
  })

  expect(shown()).toEqual({ ...laterRows, opened: 1 })
})

it('counts a single item on the line while it is open', async () => {
  render({ cards: [todo(1)] })
  await click('.pending-card-row-trigger')

  expect(shown()).toEqual({
    line: '|1 waiting for you|1 to-do|Hide ▾',
    rows: ['Sample to-do 1'],
    opened: 1,
  })
})

it('keeps the fold to the session it was made in', async () => {
  render({ cards: two })
  await click('.pending-cards-line')
  remount({ cards: two, session: { ...session, id: 'sample-other' } })

  expect(shown()).toEqual(rowsOnly)
})

it('leaves the focus and the typed text in the reply field when rows arrive', async () => {
  render({ cards: [] })
  await act(async () => {
    await userEvent.type(replyField(), 'Half a reply')
  })
  render({ cards: two })

  expect(replyState()).toEqual({
    ...rowsOnly,
    focused: true,
    value: 'Half a reply',
  })
})

it('hides the list while the phone reply is typed and restores the opened row', async () => {
  render({ cards: two, isMobile: true })
  await click('.pending-card-row-trigger')
  const states = [shown()]
  act(() => {
    replyField().focus()
  })
  states.push(shown())
  act(() => {
    replyField().blur()
  })
  states.push(shown())

  expect(states).toEqual([opened, foldedAway, opened])
})

it.each([
  { name: 'rows', folded: false },
  { name: 'folded rows', folded: true },
])(
  'closes the phone keyboard and lists the $name when the line is pressed',
  async ({ folded }) => {
    render({ cards: two, isMobile: true, defaultFolded: folded })
    act(() => {
      replyField().focus()
    })
    await click('.pending-cards-line')

    expect(shownWithFocus(replyField())).toEqual({
      ...rowsOnly,
      focused: false,
    })
  },
)

it('closes the phone keyboard and lists later rows when the line is pressed', async () => {
  render({ cards: [todo(1, { folded: true })], isMobile: true })
  act(() => {
    replyField().focus()
  })
  await click('.pending-cards-line')

  expect(shownWithFocus(replyField())).toEqual({
    ...laterRows,
    focused: false,
  })
})

it('scrolls inside the rows past four tenths of the screen', () => {
  render({ cards: Array.from({ length: 20 }, (_, index) => todo(index + 1)) })

  expect(listBox()).toEqual({
    position: 'relative',
    height: Math.round(window.innerHeight * 0.4),
    scrolls: true,
  })
})

it.each([
  {
    name: 'from the line',
    showLater: () => click('.pending-cards-line'),
    opened: 0,
  },
  {
    name: 'by a request',
    showLater: () => {
      render({
        cards: [todo(1, { folded: true })],
        requestedKey: pendingCardKey(session.id, 'todo', 1),
      })
      return Promise.resolve()
    },
    opened: 1,
  },
])(
  'keeps an item listed that is taken back from later shown $name',
  async ({ showLater, opened }) => {
    render({ cards: [todo(1)] })
    await click('.pending-cards-line')
    render({ cards: [todo(1, { folded: true })] })
    await showLater()
    render({ cards: [todo(1)] })

    expect(shown()).toEqual({
      line: '|1 waiting for you|1 to-do|Hide ▾',
      rows: ['Sample to-do 1'],
      opened,
    })
  },
)

it('folds once Later is pressed on the one waiting item', async () => {
  render({
    cards: [todo(1)],
    onAction: () => {
      render({ cards: [todo(1, { folded: true })] })
      return Promise.resolve(true)
    },
  })
  await click('.pending-card-row-trigger')
  await click('.chat-todo-later')

  expect(shown()).toEqual(laterFolded)
})
