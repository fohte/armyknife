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
          actions={{
            message: true,
            answerQuestion: true,
            interrupt: true,
            openInTerminal: true,
            rewind: false,
          }}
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

function visible(selector: string) {
  return Array.from(document.querySelectorAll(selector)).filter((element) =>
    element.checkVisibility(),
  )
}

function shown() {
  return {
    line: Array.from(
      document.querySelector('.pending-cards-line')?.children ?? [],
      (part) => part.textContent,
    ).join('|'),
    rows: visible('.pending-card-row-heading > strong').map(
      (title) => title.textContent,
    ),
    item:
      visible('.pending-card-item-heading > strong')[0]?.textContent ?? null,
    back: visible('.pending-cards-back')[0]?.textContent ?? null,
  }
}

async function click(selector: string) {
  const element = document.querySelector(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  await act(async () => {
    await userEvent.click(element)
  })
}

async function press(keys: string) {
  await act(async () => {
    await userEvent.keyboard(keys)
  })
}

function replyField() {
  const field = document.querySelector('textarea')
  if (field === null) throw new Error('Missing the reply field')
  return field
}

function focusedPart() {
  const focused = document.activeElement
  if (focused?.matches('.pending-cards-line') === true) return 'line'
  if (focused?.matches('.pending-cards-back') === true) return 'back'
  return focused?.getAttribute('data-pending-key') ?? focused?.tagName
}

function listBox() {
  const list = document.querySelector('.pending-cards-list')
  if (list === null) throw new Error('Missing the list')
  return {
    height: Math.round(list.getBoundingClientRect().height),
    scrolls: list.scrollHeight > list.clientHeight,
  }
}

const two = [todo(1), todo(2)]
const closedTwo = {
  line: '|2 waiting for you|To-do ·|Sample to-do 1|Show ▴',
  rows: [],
  item: null,
  back: null,
}
const listedTwo = {
  line: '|2 waiting for you|Hide ▾',
  rows: ['Sample to-do 1', 'Sample to-do 2'],
  item: null,
  back: null,
}
const firstOfTwo = {
  line: '|2 waiting for you|Hide ▾',
  rows: [],
  item: 'Sample to-do 1',
  back: '← All 2',
}
const onlyOpen = {
  line: '|1 waiting for you|Hide ▾',
  rows: [],
  item: 'Sample to-do 1',
  back: null,
}
const closedLater = {
  line: '|To-do · later|Sample to-do 1|Show ▴',
  rows: [],
  item: null,
  back: null,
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
  vi.restoreAllMocks()
})

it.each([
  {
    name: 'one waiting item by its kind',
    cards: [todo(1)],
    sessions: [],
    line: '|To-do|Sample to-do 1|Show ▴',
  },
  {
    name: 'several waiting items by their count and the oldest',
    cards: two,
    sessions: [],
    line: closedTwo.line,
  },
  {
    name: 'one later item in place of a count',
    cards: [todo(1, { folded: true })],
    sessions: [],
    line: closedLater.line,
  },
  {
    name: 'several later items by their count',
    cards: [todo(1, { folded: true }), todo(2, { folded: true })],
    sessions: [],
    line: '|2 for later|To-do ·|Sample to-do 1|Show ▴',
  },
  {
    name: 'the later items beside the one that waits',
    cards: [todo(1), todo(2, { folded: true })],
    sessions: [],
    line: '|To-do|Sample to-do 1|· 1 later|Show ▴',
  },
  {
    name: 'the child that sent the item',
    cards: [],
    sessions: [childReview],
    line: `|Review|crit のレビュー|From ${childReview.title}|Show ▴`,
  },
])('names on the closed line $name', ({ cards, sessions, line }) => {
  render({ cards, sessions })

  expect(shown()).toEqual({ line, rows: [], item: null, back: null })
})

it('moves between the line, the titles and an item', async () => {
  render({ cards: two })
  const states = [shown()]
  for (const selector of [
    '.pending-cards-line',
    '.pending-cards-line',
    '.pending-cards-line',
    '.pending-card-row-trigger',
    '.pending-cards-back',
    '.pending-card-row-trigger',
    '.pending-cards-line',
  ]) {
    await click(selector)
    states.push(shown())
  }

  expect(states).toEqual([
    closedTwo,
    listedTwo,
    closedTwo,
    listedTwo,
    firstOfTwo,
    listedTwo,
    firstOfTwo,
    closedTwo,
  ])
})

it.each([
  { name: 'waiting', cards: [todo(1)], opened: onlyOpen },
  {
    name: 'later',
    cards: [todo(1, { folded: true })],
    opened: { ...onlyOpen, line: '|1 for later|Hide ▾' },
  },
])('opens the only $name item without a list', async ({ cards, opened }) => {
  render({ cards })
  await click('.pending-cards-line')

  expect(shown()).toEqual(opened)
})

it.each([
  { name: 'the titles', presses: ['.pending-cards-line'] },
  {
    name: 'an item',
    presses: ['.pending-cards-line', '.pending-card-row-trigger'],
  },
])('closes $name with Escape', async ({ presses }) => {
  render({ cards: two })
  for (const selector of presses) await click(selector)
  await press('{Escape}')

  expect(shown()).toEqual(closedTwo)
})

it('stays closed when an item arrives', () => {
  render({ cards: [todo(1)] })
  render({ cards: two })

  expect(shown()).toEqual(closedTwo)
})

it('opens closed again after leaving the conversation', async () => {
  render({ cards: two })
  await click('.pending-cards-line')
  remount({ cards: two })

  expect(shown()).toEqual(closedTwo)
})

it('keeps the only item open with a way to the list when another arrives', async () => {
  render({ cards: [todo(1)] })
  await click('.pending-cards-line')
  render({ cards: two })

  expect(shown()).toEqual(firstOfTwo)
})

it('shows the item when the listed ones come down to one', async () => {
  render({ cards: two })
  await click('.pending-cards-line')
  render({ cards: [todo(1)] })

  expect(shown()).toEqual(onlyOpen)
})

it('closes once answering leaves only later items', async () => {
  const later = todo(2, { folded: true })
  render({ cards: [todo(1), later] })
  await click('.pending-cards-line')
  await click('.pending-card-row-trigger')
  render({ cards: [later] })

  expect(shown()).toEqual({
    line: '|To-do · later|Sample to-do 2|Show ▴',
    rows: [],
    item: null,
    back: null,
  })
})

it('opens the next later item after one opened by hand is answered', async () => {
  const cards = [todo(1, { folded: true }), todo(2, { folded: true })]
  render({ cards })
  await click('.pending-cards-line')
  await click('.pending-card-row-trigger')
  render({ cards: cards.slice(1) })

  expect(shown()).toEqual({
    line: '|1 for later|Hide ▾',
    rows: [],
    item: 'Sample to-do 2',
    back: null,
  })
})

it('keeps the item open through Later while something still waits', async () => {
  let later = false
  const view = () => {
    render({
      cards: [todo(1, { folded: later }), todo(2)],
      onAction: () => {
        later = !later
        view()
        return Promise.resolve(true)
      },
    })
  }
  view()
  await click('.pending-cards-line')
  await click('.pending-card-row-trigger')
  const states = []
  for (let time = 0; time < 2; time++) {
    await click('.chat-todo-later')
    states.push(shown())
  }

  expect(states).toEqual([
    { ...firstOfTwo, line: '|1 waiting for you|· 1 later|Hide ▾' },
    firstOfTwo,
  ])
})

it('closes once Later is pressed on the one waiting item', async () => {
  render({
    cards: [todo(1)],
    onAction: () => {
      render({ cards: [todo(1, { folded: true })] })
      return Promise.resolve(true)
    },
  })
  await click('.pending-cards-line')
  await click('.chat-todo-later')

  expect(shown()).toEqual(closedLater)
})

// The last waiting answer is in flight beside a later item.
const oneEach = [todo(1), todo(2, { folded: true })]
const answering = [pendingCardKey(session.id, 'todo', 1)]

it('finds the item still open when the last waiting answer fails', async () => {
  render({ cards: oneEach })
  await click('.pending-cards-line')
  await click('.pending-card-row-trigger')
  render({ cards: oneEach, pendingCardOperationKeys: answering })
  render({ cards: oneEach, pendingCardOperationKeys: [] })

  expect(shown()).toEqual({
    line: '|1 waiting for you|· 1 later|Hide ▾',
    rows: [],
    item: 'Sample to-do 1',
    back: '← All 2',
  })
})

it('opens the later item while the last waiting answer is in flight', async () => {
  render({ cards: oneEach, pendingCardOperationKeys: answering })
  await click('.pending-cards-line')

  expect(shown()).toEqual({
    line: '|1 for later|Hide ▾',
    rows: [],
    item: 'Sample to-do 2',
    back: null,
  })
})

it('opens a requested item without the list', () => {
  const onRequestedKeyHandled = vi.fn()
  render({
    cards: two,
    requestedKey: pendingCardKey(session.id, 'todo', 1),
    onRequestedKeyHandled,
  })

  const actual = () => ({
    view: shown(),
    handled: onRequestedKeyHandled.mock.calls,
  })
  expect(actual()).toEqual({ view: firstOfTwo, handled: [[]] })
})

it('reports as open only while an item is on screen', async () => {
  const onOpenChange = vi.fn()
  render({ cards: two, onOpenChange })
  for (const selector of [
    '.pending-cards-line',
    '.pending-card-row-trigger',
    '.pending-cards-line',
  ]) {
    await click(selector)
  }

  expect(onOpenChange.mock.calls).toEqual([[false], [true], [false]])
})

it('keeps the focus through opening, going back and closing', async () => {
  render({ cards: two })
  document.querySelector<HTMLButtonElement>('.pending-cards-line')?.focus()
  await press('{Enter}')
  const focused = [focusedPart()]
  document
    .querySelector<HTMLButtonElement>('.pending-card-row-trigger')
    ?.focus()
  // Into the item, back to the list, into the item again and closed.
  for (const keys of ['{Enter}', '{Enter}', '{Enter}', '{Escape}']) {
    await press(keys)
    focused.push(focusedPart())
  }

  expect(focused).toEqual([
    'line',
    'back',
    pendingCardKey(session.id, 'todo', 1),
    'back',
    'line',
  ])
})

it('leaves the focus and the typed text in the reply field when items arrive', async () => {
  render({ cards: [] })
  await act(async () => {
    await userEvent.type(replyField(), 'Half a reply')
  })
  render({ cards: two })

  const actual = () => ({
    ...shown(),
    focused: focusedPart(),
    value: replyField().value,
  })
  expect(actual()).toEqual({
    ...closedTwo,
    focused: 'TEXTAREA',
    value: 'Half a reply',
  })
})

it('hides the item while the phone reply is typed and shows it again', async () => {
  render({ cards: two, isMobile: true })
  await click('.pending-cards-line')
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

  expect(states).toEqual([firstOfTwo, closedTwo, firstOfTwo])
})

it.each([
  { name: 'the titles from a closed line', presses: [], opened: listedTwo },
  {
    name: 'the item that the keyboard hid',
    presses: ['.pending-cards-line', '.pending-card-row-trigger'],
    opened: firstOfTwo,
  },
])('closes the phone keyboard and opens $name', async ({ presses, opened }) => {
  render({ cards: two, isMobile: true })
  for (const selector of presses) await click(selector)
  act(() => {
    replyField().focus()
  })
  await click('.pending-cards-line')

  const actual = () => ({
    ...shown(),
    replyFocused: document.activeElement === replyField(),
  })
  expect(actual()).toEqual({ ...opened, replyFocused: false })
})

it('scrolls inside the list past its height limit', async () => {
  render({ cards: Array.from({ length: 20 }, (_, index) => todo(index + 1)) })
  await click('.pending-cards-line')

  expect(listBox()).toEqual({ height: 198, scrolls: true })
})

it.each([
  {
    name: 'opens what waits once the later item is answered',
    cards: [todo(1)],
    expected: onlyOpen,
  },
  {
    name: 'keeps the later item open once what waits is answered',
    cards: [todo(2, { folded: true })],
    expected: {
      line: '|1 for later|Hide ▾',
      rows: [],
      item: 'Sample to-do 2',
      back: null,
    },
  },
])('$name, with the later one opened by hand', async ({ cards, expected }) => {
  render({ cards: oneEach })
  await click('.pending-cards-line')
  await click(
    `.pending-card-row-trigger[data-pending-key="${pendingCardKey(session.id, 'todo', 2)}"]`,
  )
  render({ cards })

  expect(shown()).toEqual(expected)
})
