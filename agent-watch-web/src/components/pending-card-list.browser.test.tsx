import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { PendingCards } from '#components/pending-cards'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { PendingCard, Session } from '#types'

const session: Session = {
  id: 'sample-parent',
  category: 'needs_action',
  kind: null,
  isPaused: false,
  title: 'Review the sample flow',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/sample',
  project: 'sample flow',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

type Sender = { sessionId: string; sessionTitle: string; own?: true }

const own: Sender = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
}
const childA: Sender = {
  sessionId: 'sample-child-a',
  sessionTitle: 'Update the sample guide',
}
const childB: Sender = {
  sessionId: 'sample-child-b',
  sessionTitle: 'Check the sample links',
}

function todo(
  sender: Sender,
  title: string,
  minute: number,
  later = false,
): PendingCard {
  return {
    ...sender,
    item: {
      type: 'todo',
      seq: minute,
      title,
      detail: 'Check the sample result.',
      folded: later,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: `2026-01-01T00:0${String(minute)}:00Z`,
      comment: null,
    },
  }
}

// Waiting since 2001, so it is older than every card below.
const childReview = sessionWaitingForCritReview(childA.sessionId, {
  ancestorSessionIds: [session.id],
  title: childA.sessionTitle,
  elapsedSeconds: Math.floor(
    (Date.now() - Date.parse('2001-01-01T00:00:00Z')) / 1_000,
  ),
})

let container: HTMLDivElement
let root: Root | null = null

function render(
  overrides: Partial<ComponentProps<typeof PendingCards>> &
    Pick<ComponentProps<typeof PendingCards>, 'cards'>,
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <PendingCards
        session={session}
        sessions={[]}
        isMobile={false}
        defaultOpen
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
      />,
    )
  })
}

function renderedGroups() {
  return Array.from(
    document.querySelectorAll('.pending-cards-group'),
    (group) =>
      Array.from(
        group.querySelectorAll(
          '.pending-cards-group-heading, .pending-card-row-heading',
        ),
        (line) =>
          Array.from(line.childNodes, (part) => part.textContent).join('|'),
      ),
  )
}

function openedTitle() {
  return document.querySelector('.pending-card-item-heading > strong')
    ?.textContent
}

async function click(selector: string) {
  const element = document.querySelector(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  await act(async () => {
    await userEvent.click(element)
  })
}

beforeEach(() => {
  container = document.createElement('div')
  container.style.paddingTop = 'calc(100dvh - 80px)'
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
})

it.each([
  {
    name: 'the own group first, then children by their oldest waiting item',
    sessions: [childReview],
    cards: [
      todo(childB, 'B waiting', 1),
      todo(childA, 'A later', 2, true),
      todo(childA, 'A waiting', 3),
      todo(own, 'Own later', 4, true),
      todo(own, 'Own waiting', 5),
    ],
    expected: [
      ['This session', 'Own waiting', 'Own later|later'],
      [
        `${childA.sessionTitle}|↗`,
        'crit のレビュー',
        'A waiting',
        'A later|later',
      ],
      [`${childB.sessionTitle}|↗`, 'B waiting'],
    ],
  },
  {
    name: 'later-only groups last, comparing children by what waits',
    sessions: [],
    cards: [
      todo(childA, 'A later', 1, true),
      todo(own, 'Own later', 2, true),
      todo(childB, 'B waiting', 3),
      todo(childA, 'A waiting', 4),
    ],
    expected: [
      [`${childB.sessionTitle}|↗`, 'B waiting'],
      [`${childA.sessionTitle}|↗`, 'A waiting', 'A later|later'],
      ['This session', 'Own later|later'],
    ],
  },
  {
    name: 'a review after an older card of the same session',
    sessions: [
      sessionWaitingForCritReview(childA.sessionId, {
        ancestorSessionIds: [session.id],
        title: childA.sessionTitle,
      }),
    ],
    cards: [todo(childA, 'Older than the review', 1)],
    expected: [
      [`${childA.sessionTitle}|↗`, 'Older than the review', 'crit のレビュー'],
    ],
  },
  {
    name: 'no heading for own items alone',
    sessions: [],
    cards: [todo(own, 'First', 1), todo(own, 'Second', 2)],
    expected: [['First', 'Second']],
  },
  {
    name: 'a heading for a single child',
    sessions: [],
    cards: [todo(childA, 'First', 1), todo(childA, 'Second', 2)],
    expected: [[`${childA.sessionTitle}|↗`, 'First', 'Second']],
  },
])('lists $name', ({ sessions, cards, expected }) => {
  render({ sessions, cards })

  expect(renderedGroups()).toEqual(expected)
})

it('opens the child conversation from its heading', async () => {
  const onSelectSession = vi.fn()
  render({
    cards: [todo(childA, 'First', 1), todo(childA, 'Second', 2)],
    onSelectSession,
  })
  await click('a.pending-cards-group-heading')

  expect(onSelectSession.mock.calls).toEqual([[childA.sessionId]])
})

it.each([
  { list: 'the desktop list', isMobile: false },
  { list: 'the phone list', isMobile: true },
])(
  'keeps the heading on top of $list without covering a focused row',
  async ({ isMobile }) => {
    container.style.paddingTop = ''
    render({
      cards: Array.from({ length: 9 }, (_, index) =>
        todo(childA, `Item ${String(index + 1)}`, index + 1),
      ),
      isMobile,
    })
    const find = (selector: string) => {
      const element = document.querySelector<HTMLElement>(selector)
      if (element === null) throw new Error(`Missing element: ${selector}`)
      return element
    }
    const rowSelector = `[data-pending-key="${childA.sessionId}:todo:4"]`
    const measure = () => {
      const list = find('.pending-cards-list').getBoundingClientRect()
      const heading = find(
        '.pending-cards-group-heading',
      ).getBoundingClientRect()
      const row = find(rowSelector).getBoundingClientRect()
      return {
        headingOffset: Math.round(heading.top - list.top),
        rowClear:
          Math.round(row.top) >= Math.round(heading.bottom) &&
          Math.round(row.bottom) <= Math.round(list.bottom),
      }
    }
    // Scrolls the row to the top of the list, behind the stuck heading.
    find('.pending-cards-list').scrollTop +=
      find(rowSelector).getBoundingClientRect().top -
      find('.pending-cards-list').getBoundingClientRect().top
    const covered = measure()
    act(() => {
      find(rowSelector).focus()
    })
    const focused = measure()
    await click(rowSelector)
    await click('.pending-cards-back')
    const back = measure()

    const actual = () => ({ covered, focused, back })
    expect(actual()).toEqual({
      covered: { headingOffset: 0, rowClear: false },
      focused: { headingOffset: 0, rowClear: true },
      back: { headingOffset: 0, rowClear: true },
    })
  },
)

it('opens the child conversation from the sender of an item', async () => {
  const onSelectSession = vi.fn()
  render({ cards: [todo(childA, 'Child item', 1)], onSelectSession })
  await click('.pending-card-item-from')

  expect(onSelectSession.mock.calls).toEqual([[childA.sessionId]])
})

it('opens the rest of a session before the next one', () => {
  const childFirst = todo(childA, 'Child first', 1)
  const ownFirst = todo(own, 'Own first', 2)
  const childSecond = todo(childA, 'Child second', 3)
  const ownSecond = todo(own, 'Own second', 4)
  render({
    cards: [childFirst, ownFirst, childSecond, ownSecond],
    defaultItemKey: `${session.id}:todo:2`,
  })
  const opened = [openedTitle()]
  render({ cards: [childFirst, childSecond, ownSecond] })
  opened.push(openedTitle())
  render({ cards: [childFirst, childSecond] })
  opened.push(openedTitle())
  render({ cards: [childSecond] })
  opened.push(openedTitle())

  expect(opened).toEqual([
    'Own first',
    'Own second',
    'Child first',
    'Child second',
  ])
})

const a1 = todo(childA, 'A first', 1)
const a2Later = todo(childA, 'A later', 2, true)
const b1 = todo(childB, 'B first', 3)
const ownFirst = todo(own, 'Own first', 4)
const ownSecond = todo(own, 'Own second', 5)
const ownThird = todo(own, 'Own third', 6)
const aPutOff = todo(childA, 'A put off', 1, true)
const aPutOffToo = todo(childA, 'A put off too', 2, true)
const bPutOff = todo(childB, 'B put off', 3, true)

it.each([
  {
    name: 'the next waiting item, past a later one',
    cards: [a1, a2Later, b1],
    selected: 'A first',
    remaining: [a2Later, b1],
    expected: 'B first',
  },
  {
    name: 'the first waiting item when none follows',
    cards: [a1, a2Later, b1],
    selected: 'B first',
    remaining: [a1, a2Later],
    expected: 'A first',
  },
  {
    name: 'nothing once only a later one is left',
    cards: [a1, a2Later, b1],
    selected: 'A first',
    remaining: [a2Later],
    expected: undefined,
  },
  {
    name: 'the following item of the same session before an earlier one',
    cards: [ownFirst, ownSecond, ownThird],
    selected: 'Own second',
    remaining: [ownFirst, ownThird],
    expected: 'Own third',
  },
  {
    name: 'an earlier item of the same session before the next session',
    cards: [ownFirst, ownSecond, b1],
    selected: 'Own second',
    remaining: [ownFirst, b1],
    expected: 'Own first',
  },
  {
    name: 'an earlier later item of the same session before the next session',
    cards: [aPutOff, aPutOffToo, bPutOff],
    selected: 'A put off too',
    remaining: [aPutOff, bPutOff],
    expected: 'A put off',
  },
])(
  'opens $name after an answer',
  async ({ cards, selected, remaining, expected }) => {
    render({ cards })
    await click(`[aria-label^="To-do ${selected}"]`)
    render({ cards: remaining })

    expect(openedTitle()).toBe(expected)
  },
)

it.each([
  {
    name: 'one child item',
    cards: [todo(childA, 'Item', 1)],
    expected: `From ${childA.sessionTitle}`,
  },
  { name: 'one own item', cards: [todo(own, 'Item', 1)], expected: null },
  {
    name: 'the oldest of two child items',
    cards: [todo(childB, 'Item', 1), todo(childA, 'Other', 2)],
    expected: `From ${childB.sessionTitle}`,
  },
  {
    name: 'the oldest item, though the list starts with an own one',
    cards: [todo(childA, 'Item', 1), todo(own, 'Other', 2)],
    expected: `From ${childA.sessionTitle}`,
  },
])('names a child on the line: $name', ({ cards, expected }) => {
  render({ cards, defaultOpen: false })

  expect(
    document.querySelector('.pending-cards-from')?.textContent ?? null,
  ).toBe(expected)
})

it('cuts the child title on a narrow line before the item title', async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(390, 844)
  render({
    cards: [
      todo(
        {
          sessionId: childA.sessionId,
          sessionTitle: 'Update every page of the sample guide '.repeat(3),
        },
        'Check the sample result',
        1,
      ),
    ],
    isMobile: true,
    defaultOpen: false,
  })
  const isCut = (selector: string) => {
    const element = document.querySelector(selector)
    return element === null ? null : element.scrollWidth > element.clientWidth
  }

  const actual = () => ({
    title: isCut('.pending-cards-detail'),
    from: isCut('.pending-cards-from'),
  })
  expect(actual()).toEqual({ title: false, from: true })
})
