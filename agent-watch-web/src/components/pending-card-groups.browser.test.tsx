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
// The same title as childA, from another session.
const childB: Sender = {
  sessionId: 'sample-child-b',
  sessionTitle: childA.sessionTitle,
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

function proposal(sender: Sender, title: string, minute: number): PendingCard {
  return {
    ...sender,
    item: {
      type: 'proposal',
      seq: minute,
      title,
      summary: 'Choose a sample option.',
      options: [],
      answer: null,
      resolved: false,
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

// The open list comes with a hidden copy of its rows, which keeps their room.
function list() {
  const element = document.querySelector('.pending-cards-list')
  if (element === null) throw new Error('Missing the list')
  return page.elementLocator(element)
}

function renderedGroups() {
  return Array.from(
    document.querySelectorAll('.pending-cards-list .pending-cards-group'),
    (group) => ({
      label: group.getAttribute('aria-label'),
      heading:
        group.querySelector('.pending-cards-group-link, h3')?.textContent ??
        null,
      rows: Array.from(
        group.querySelectorAll('.pending-card-row-heading > strong'),
        (title) => title.textContent,
      ),
    }),
  )
}

function expandedTitle() {
  return document.querySelector(
    '.pending-card-row-trigger[aria-expanded="true"] + * strong',
  )?.textContent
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
    name: 'only own items have no heading',
    sessions: [],
    cards: [todo(own, 'Own second', 2), todo(own, 'Own first', 1)],
    expected: [
      {
        label: 'This session',
        heading: null,
        rows: ['Own first', 'Own second'],
      },
    ],
  },
  {
    name: 'a single child item still has its heading',
    sessions: [],
    cards: [todo(childA, 'Child item', 1)],
    expected: [
      {
        label: childA.sessionTitle,
        heading: `${childA.sessionTitle}↗`,
        rows: ['Child item'],
      },
    ],
  },
  {
    name: 'own items lead, then children by their oldest waiting item',
    sessions: [childReview],
    cards: [
      todo(childB, 'B waiting', 1),
      todo(childA, 'A later', 2, true),
      proposal(childA, 'A waiting', 3),
      todo(own, 'Own later', 4, true),
      todo(own, 'Own waiting', 5),
    ],
    expected: [
      {
        label: 'This session',
        heading: 'This session',
        rows: ['Own waiting', 'Own later'],
      },
      {
        label: childA.sessionTitle,
        heading: `${childA.sessionTitle}↗`,
        rows: ['crit のレビュー', 'A waiting', 'A later'],
      },
      {
        label: childB.sessionTitle,
        heading: `${childB.sessionTitle}↗`,
        rows: ['B waiting'],
      },
    ],
  },
  {
    name: 'a later-only own group follows a waiting child',
    sessions: [],
    cards: [todo(own, 'Own later', 1, true), todo(childA, 'A waiting', 2)],
    expected: [
      {
        label: childA.sessionTitle,
        heading: `${childA.sessionTitle}↗`,
        rows: ['A waiting'],
      },
      {
        label: 'This session',
        heading: 'This session',
        rows: ['Own later'],
      },
    ],
  },
])('groups by sending session: $name', ({ sessions, cards, expected }) => {
  render({ sessions, cards })

  expect(renderedGroups()).toEqual(expected)
})

it('opens the child conversation from its group heading', async () => {
  const onSelectSession = vi.fn()
  render({ sessions: [childReview], cards: [], onSelectSession })
  await act(async () => {
    await userEvent.click(
      list().getByRole('link', { name: childA.sessionTitle }).element(),
    )
  })

  expect(onSelectSession.mock.calls).toEqual([[childA.sessionId]])
})

it('opens rows in the order they are shown as each one is answered', () => {
  const oldestChild = todo(childA, 'Child item', 1)
  const ownFirst = todo(own, 'Own first', 2)
  const ownSecond = todo(own, 'Own second', 3)
  render({ cards: [oldestChild, ownFirst, ownSecond] })
  const opened = [expandedTitle()]
  render({ cards: [oldestChild, ownSecond] })
  opened.push(expandedTitle())
  render({ cards: [oldestChild] })
  opened.push(expandedTitle())

  expect(opened).toEqual(['Own first', 'Own second', 'Child item'])
})

const a1 = todo(childA, 'A first', 1)
const a2Later = todo(childA, 'A later', 2, true)
const b1 = todo(childB, 'B first', 3)

it.each([
  {
    name: 'the next waiting row, past a later one',
    selected: 'A first',
    remaining: [a2Later, b1],
    expected: 'B first',
  },
  {
    name: 'the first waiting row when none follows',
    selected: 'B first',
    remaining: [a1, a2Later],
    expected: 'A first',
  },
  {
    name: 'no row once only a later one is left',
    selected: 'A first',
    remaining: [a2Later],
    expected: undefined,
  },
])('opens $name after an answer', async ({ selected, remaining, expected }) => {
  render({ cards: [a1, a2Later, b1], defaultOpen: false })
  await act(async () => {
    await userEvent.click(
      list()
        .getByRole('button', { name: `To-do ${selected}`, exact: true })
        .element(),
    )
  })
  render({ cards: remaining })

  expect(expandedTitle()).toBe(expected)
})

it('keeps the open row when putting it off moves its group', () => {
  const childTodo = todo(childA, 'A item', 1)
  const otherTodo = todo(childB, 'B item', 2)
  render({ cards: [childTodo, otherTodo] })
  render({ cards: [todo(childA, 'A item', 1, true), otherTodo] })

  function getRenderedState() {
    return {
      rows: renderedGroups().flatMap((group) => group.rows),
      expanded: expandedTitle(),
    }
  }

  expect(getRenderedState()).toEqual({
    rows: ['B item', 'A item'],
    expanded: 'A item',
  })
})

it.each([
  {
    name: 'one child item',
    cards: [todo(childA, 'Item', 1)],
    expected: `From ${childA.sessionTitle}`,
  },
  { name: 'one own item', cards: [todo(own, 'Item', 1)], expected: null },
  {
    name: 'two child items',
    cards: [todo(childA, 'Item', 1), todo(childA, 'Other', 2)],
    expected: null,
  },
])(
  'names a child on the line only for its single item: $name',
  ({ cards, expected }) => {
    render({ cards, defaultOpen: false, defaultFolded: true })

    expect(
      document.querySelector('.pending-cards-from')?.textContent ?? null,
    ).toBe(expected)
  },
)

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
    defaultFolded: true,
  })
  const isCut = (selector: string) => {
    const element = document.querySelector(selector)
    return element === null ? null : element.scrollWidth > element.clientWidth
  }

  function getCutParts() {
    return {
      title: isCut('.pending-cards-detail'),
      from: isCut('.pending-cards-from'),
    }
  }

  expect(getCutParts()).toEqual({ title: false, from: true })
})
