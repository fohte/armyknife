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

function renderedRows() {
  return Array.from(
    document.querySelectorAll('.pending-card-row-heading'),
    (heading) => Array.from(heading.children, (part) => part.textContent),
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

it('lists by waiting time, later items last, naming each child', () => {
  render({
    sessions: [childReview],
    cards: [
      todo(childB, 'B waiting', 1),
      todo(childA, 'A later', 2, true),
      todo(childA, 'A waiting', 3),
      todo(own, 'Own later', 4, true),
      todo(own, 'Own waiting', 5),
    ],
  })

  expect(renderedRows()).toEqual([
    ['crit のレビュー', `From ${childA.sessionTitle}`],
    ['B waiting', `From ${childB.sessionTitle}`],
    ['A waiting', `From ${childA.sessionTitle}`],
    ['Own waiting'],
    ['A later', `From ${childA.sessionTitle} · later`],
    ['Own later', 'later'],
  ])
})

it('opens the child conversation from the sender of an item', async () => {
  const onSelectSession = vi.fn()
  render({ cards: [todo(childA, 'Child item', 1)], onSelectSession })
  await click('.pending-card-item-from')

  expect(onSelectSession.mock.calls).toEqual([[childA.sessionId]])
})

it('opens items in the order they are listed as each one is answered', () => {
  const oldestChild = todo(childA, 'Child item', 1)
  const ownFirst = todo(own, 'Own first', 2)
  const ownSecond = todo(own, 'Own second', 3)
  render({
    cards: [oldestChild, ownFirst, ownSecond],
    defaultItemKey: 'sample-child-a:todo:1',
  })
  const opened = [openedTitle()]
  render({ cards: [ownFirst, ownSecond] })
  opened.push(openedTitle())
  render({ cards: [ownSecond] })
  opened.push(openedTitle())

  expect(opened).toEqual(['Child item', 'Own first', 'Own second'])
})

const a1 = todo(childA, 'A first', 1)
const a2Later = todo(childA, 'A later', 2, true)
const b1 = todo(childB, 'B first', 3)

it.each([
  {
    name: 'the next waiting item, past a later one',
    selected: 'A first',
    remaining: [a2Later, b1],
    expected: 'B first',
  },
  {
    name: 'the first waiting item when none follows',
    selected: 'B first',
    remaining: [a1, a2Later],
    expected: 'A first',
  },
  {
    name: 'nothing once only a later one is left',
    selected: 'A first',
    remaining: [a2Later],
    expected: undefined,
  },
])('opens $name after an answer', async ({ selected, remaining, expected }) => {
  render({ cards: [a1, a2Later, b1] })
  await click(`[aria-label^="To-do ${selected}"]`)
  render({ cards: remaining })

  expect(openedTitle()).toBe(expected)
})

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
