import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import type { ChatItem, PendingCard, Session, SessionActions } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const parent = sessionWaitingForCritReview('fixture-parent', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
})
const children = ['first', 'second'].map((name) =>
  sessionWaitingForCritReview(`fixture-${name}`, {
    title: `Sample ${name} child`,
    isWaitingForCritReview: false,
  }),
)

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const messages: ChatItem[] = Array.from({ length: 30 }, (_, index) => ({
  type: 'assistant',
  text: `Sample message ${String(index)}`,
}))

function todo(seq: number, session: Session = parent): PendingCard {
  return sampleTodo(session, seq)
}

// Forty items from three sessions, the last of them with a body taller than the
// screen.
const manyCards = [parent, ...children].flatMap((session, group) =>
  Array.from({ length: group === 2 ? 14 : 13 }, (_, index): PendingCard => {
    const card = { ...todo(group * 13 + index + 1, session), own: group === 0 }
    return group === 2 && index === 13 && card.item.type === 'todo'
      ? {
          ...card,
          item: { ...card.item, detail: 'Sample line\n\n'.repeat(60) },
        }
      : card
  }),
)

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  window.localStorage.clear()
  vi.unstubAllGlobals()
})

function requireElement<T extends Element>(element: T | null | undefined): T {
  if (element === null || element === undefined) {
    throw new Error('Expected element was not rendered')
  }
  return element
}

function find(selector: string) {
  return requireElement(container.querySelector<HTMLElement>(selector))
}

async function nextFrames() {
  await act(async () => {
    await new Promise((resolve) => {
      window.requestAnimationFrame(() => window.requestAnimationFrame(resolve))
    })
  })
}

async function render(
  overrides: Partial<ComponentProps<typeof ConversationPaneView>>,
  height = 600,
) {
  container.style.cssText = `display:flex;flex-direction:column;height:${String(height)}px`
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={parent}
        sessions={[parent, ...children]}
        messages={messages}
        actions={actions}
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
        {...overrides}
      />,
    )
  })
  await nextFrames()
}

async function press(element: Element) {
  await act(async () => {
    await userEvent.click(element)
  })
  await nextFrames()
}

function row(index: number) {
  return requireElement(
    Array.from(
      container.querySelectorAll(
        '.pending-cards-list .pending-card-row-trigger',
      ),
    ).at(index),
  )
}

function top(selector: string) {
  return Math.round(find(selector).getBoundingClientRect().top)
}

function layout() {
  const scroll = find('.conversation-scroll')
  return {
    lineTop: top('.pending-cards-line'),
    conversationHeight: scroll.clientHeight,
    scrollTop: scroll.scrollTop,
  }
}

async function scrollConversationUp() {
  const scroll = find('.conversation-scroll')
  act(() => {
    scroll.dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: -1 }))
    scroll.scrollTop -= 200
  })
  await nextFrames()
}

it('keeps the line and the conversation where they are while a row is opened', async () => {
  await render({ pendingDescendantCards: [1, 2, 3].map((seq) => todo(seq)) })
  await scrollConversationUp()
  const rows = layout()
  const rowsListTop = top('.pending-cards-list')

  await press(row(0))
  const opened = layout()
  const grew = top('.pending-cards-list') < rowsListTop
  await press(find('.pending-cards-line'))
  const foldedLineTop = top('.pending-cards-line')
  const actual = () => ({ opened, grew, foldedLineTop })

  expect(actual()).toEqual({
    opened: rows,
    grew: true,
    foldedLineTop: rows.lineTop,
  })
})

it('keeps the room of the rows alone while items arrive under an opened row', async () => {
  await render({ pendingDescendantCards: [1, 2].map((seq) => todo(seq)) })
  await press(row(0))
  const cards = [1, 2, 3, 4].map((seq) => todo(seq))
  await render({ pendingDescendantCards: cards })
  const whileOpen = layout()

  await press(row(0))

  expect(whileOpen).toEqual(layout())
})

it.each([{ height: 500 }, { height: 800 }])(
  'keeps the opened last title in view below the header at $height px',
  async ({ height }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(1024, height)
    await render({ pendingDescendantCards: manyCards }, height)

    await press(row(-1))
    const measure = () => {
      const list = find('.pending-cards-list').getBoundingClientRect()
      const title = row(-1).getBoundingClientRect()
      return {
        belowHeader:
          list.top >=
          find('.conversation-header').getBoundingClientRect().bottom,
        titleShown: title.top >= list.top && title.bottom <= list.bottom,
      }
    }
    const atOpen = measure()
    act(() => {
      const list = find('.pending-cards-list')
      list.scrollTop = list.scrollHeight
    })
    await nextFrames()
    const states = () => [atOpen, measure()]

    expect(states()).toEqual([
      { belowHeader: true, titleShown: true },
      { belowHeader: true, titleShown: true },
    ])
  },
)

const proposal: PendingCard = {
  sessionId: parent.id,
  sessionTitle: parent.title,
  own: true,
  item: {
    type: 'proposal',
    seq: 1,
    title: 'Sample proposal',
    summary: 'Select one sample option.',
    options: ['First option', 'Second option'].map((label) => ({
      label,
      description: null,
      pros: [],
      cons: [],
      recommended: false,
    })),
    answer: null,
    resolved: false,
    resolution: null,
    createdAt: '2026-01-01T00:00:00Z',
    comment: null,
  },
}

it('keeps the phone keyboard up while an option of the card is picked', async () => {
  await render({ pendingDescendantCards: [proposal], isMobile: true })
  await press(row(0))
  await press(find('.chat-proposal-comment'))
  await press(
    requireElement(
      container.querySelectorAll('.chat-proposal-option input').item(1),
    ),
  )

  function state() {
    return {
      focused: document.activeElement === find('.chat-proposal-comment'),
      checked: Array.from(
        container.querySelectorAll<HTMLInputElement>(
          '.chat-proposal-option input',
        ),
        (input) => input.checked,
      ),
    }
  }

  expect(state()).toEqual({ focused: true, checked: [false, true] })
})

it('keeps only the opened row while its phone comment is typed', async () => {
  await render({
    pendingDescendantCards: [1, 2].map((seq) => todo(seq)),
    isMobile: true,
  })
  await press(row(0))
  await press(find('.chat-todo-comment'))
  await act(async () => {
    await userEvent.keyboard('Sample note')
  })

  function visible(selector: string) {
    return Array.from(container.querySelectorAll(selector)).filter((element) =>
      element.checkVisibility(),
    )
  }

  function state() {
    const comment = requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
    )
    return {
      rows: visible(
        '.pending-cards-list .pending-card-row-heading > strong',
      ).map((title) => title.textContent),
      line: visible('.pending-cards-line').length,
      composer: visible('.conversation-composer').length,
      focused: document.activeElement === comment,
      comment: comment.value,
    }
  }

  const typing = state()
  act(() => {
    find('.chat-todo-comment').blur()
  })
  await nextFrames()
  const states = () => [typing, state()]

  expect(states()).toEqual([
    {
      rows: ['Sample to-do 1'],
      line: 0,
      composer: 0,
      focused: true,
      comment: 'Sample note',
    },
    {
      rows: ['Sample to-do 1', 'Sample to-do 2'],
      line: 1,
      composer: 1,
      focused: false,
      comment: 'Sample note',
    },
  ])
})

it('keeps the phone line where it is while the list and a row open and close', async () => {
  await render({
    pendingDescendantCards: [1, 2, 3].map((seq) => todo(seq)),
    isMobile: true,
  })
  const tops = [top('.pending-cards-line')]
  for (const target of [
    () => row(0),
    () => row(0),
    () => row(0),
    () => find('.pending-cards-line'),
    () => find('.pending-cards-line'),
  ]) {
    await press(target())
    tops.push(top('.pending-cards-line'))
  }

  expect(tops).toEqual(Array<number | undefined>(6).fill(tops[0]))
})

it('grows the opened list no further than 620 px on a tall screen', async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(1024, 1000)
  await render({ pendingDescendantCards: manyCards }, 1000)

  await press(row(-1))

  expect(find('.pending-cards-list').getBoundingClientRect().height).toBe(620)
})
