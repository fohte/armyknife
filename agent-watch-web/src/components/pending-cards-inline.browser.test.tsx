import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { userEvent } from 'vitest/browser'

import { PendingCards } from '#components/pending-cards'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { PendingCard } from '#types'

const session = sessionWaitingForCritReview('sample-parent', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
})
const childReview = sessionWaitingForCritReview('sample-child', {
  ancestorSessionIds: [session.id],
})

function todo(
  seq: number,
  { folded = false }: { folded?: boolean } = {},
): PendingCard {
  return {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: {
      type: 'todo',
      seq,
      title: `Sample to-do ${String(seq)}`,
      detail: null,
      folded,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: `2026-01-01T00:0${String(seq)}:00Z`,
      comment: null,
    },
  }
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

function shown() {
  return {
    line: Array.from(
      document.querySelector('.pending-cards-line')?.children ?? [],
      (part) => part.textContent,
    ).join('|'),
    rows: Array.from(
      document.querySelectorAll('.pending-card-row-trigger strong'),
      (title) => title.textContent,
    ),
    opened: document.querySelectorAll('.pending-card-body').length,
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
  line: '|2 waiting for you|2 to-dos|▾',
  rows: ['Sample to-do 1', 'Sample to-do 2'],
  opened: 0,
}
const foldedAway = {
  line: '|2 waiting for you|2 to-dos|▴',
  rows: [],
  opened: 0,
}
const opened = { ...rowsOnly, opened: 1 }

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
})

it.each([
  {
    name: 'one waiting item as a count',
    cards: [todo(1)],
    expected: {
      line: '|1 waiting for you|1 to-do|▾',
      rows: ['Sample to-do 1'],
      opened: 0,
    },
  },
  {
    name: 'no rows for later items alone',
    cards: [todo(1, { folded: true })],
    expected: {
      line: '|To-do · later|Sample to-do 1|▴',
      rows: [],
      opened: 0,
    },
  },
])('shows $name at first', ({ cards, expected }) => {
  render({ cards })

  expect(shown()).toEqual(expected)
})

it('names a single item on the line once folded', async () => {
  render({ cards: [todo(1)] })
  await click('.pending-cards-line')

  expect(shown()).toEqual({
    line: '|To-do|Sample to-do 1|▴',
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
  ]) {
    await click(selector)
    states.push(shown())
  }
  await click('.pending-card-row-trigger')
  await act(async () => {
    await userEvent.keyboard('{Escape}')
  })
  states.push(shown())

  expect(states).toEqual([
    rowsOnly,
    foldedAway,
    rowsOnly,
    opened,
    rowsOnly,
    rowsOnly,
  ])
})

it('returns to the rows when the phone sheet is closed', async () => {
  render({ cards: two, isMobile: true })
  await click('.pending-card-row-trigger')
  const whileOpen = shown()
  await click('.pending-cards-close')

  expect(whileOpen).toEqual(opened)
  expect(shown()).toEqual(rowsOnly)
})

it('keeps the focus on the row that opens', async () => {
  render({ cards: two })
  const row = document.querySelector<HTMLButtonElement>(
    '.pending-card-row-trigger',
  )
  row?.focus()
  await act(async () => {
    await userEvent.keyboard('{Enter}')
  })

  expect(shownWithFocus(row)).toEqual({ ...opened, focused: true })
})

it.each([
  { name: 'the same items', cards: two, expected: foldedAway },
  {
    name: 'fewer items',
    cards: [todo(1)],
    expected: { line: '|To-do|Sample to-do 1|▴', rows: [], opened: 0 },
  },
  {
    name: 'a new item',
    cards: [...two, todo(3)],
    expected: {
      line: '|3 waiting for you|3 to-dos|▾',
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

it('brings the rows back when a finished review is asked for again', async () => {
  render({ cards: [], sessions: [childReview] })
  await click('.pending-cards-line')
  render({
    cards: [],
    sessions: [{ ...childReview, isWaitingForCritReview: false }],
  })
  render({ cards: [], sessions: [childReview] })

  expect(shown().rows).toEqual(['crit のレビュー'])
})

it('leaves the focus and the typed text in the reply field when rows arrive', async () => {
  render({ cards: [] })
  await act(async () => {
    await userEvent.type(replyField(), 'Half a reply')
  })
  render({ cards: two })

  expect(shownWithFocus(replyField())).toEqual({ ...rowsOnly, focused: true })
  expect(replyField().value).toBe('Half a reply')
})

it('lists no rows while a phone field is focused', () => {
  render({ cards: two, isMobile: true })
  act(() => {
    replyField().focus()
  })
  const whileTyping = shown()
  act(() => {
    replyField().blur()
  })

  expect(whileTyping).toEqual(foldedAway)
  expect(shown()).toEqual(rowsOnly)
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

it('scrolls inside the rows past four tenths of the screen', () => {
  render({ cards: Array.from({ length: 9 }, (_, index) => todo(index + 1)) })

  expect(listBox()).toEqual({
    position: 'static',
    height: Math.round(window.innerHeight * 0.4),
    scrolls: true,
  })
})
