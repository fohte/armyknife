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

// Forty items from three sessions, the last of them with a long body.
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

const pressLine = () => press(find('.pending-cards-line'))

function row(index: number) {
  return requireElement(
    Array.from(
      container.querySelectorAll(
        '.pending-cards-list .pending-card-row-trigger',
      ),
    ).at(index),
  )
}

async function openItem(index: number) {
  await pressLine()
  await press(row(index))
}

// The long body opens folded to two lines, too short to scroll.
async function openLongItem() {
  await openItem(-1)
  await press(find('.pending-card-item .collapsible-text__toggle'))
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

it('shrinks the conversation under a line that stays, keeping the reading position', async () => {
  await render({ pendingDescendantCards: [1, 2, 3].map((seq) => todo(seq)) })
  await scrollConversationUp()
  const closed = layout()

  await pressLine()
  const listed = layout()
  await press(row(0))
  const opened = layout()
  await pressLine()

  const compared = (state: ReturnType<typeof layout>) => ({
    lineTop: state.lineTop,
    scrollTop: state.scrollTop,
    shrunk: state.conversationHeight < closed.conversationHeight,
  })
  const shrunk = {
    lineTop: closed.lineTop,
    scrollTop: closed.scrollTop,
    shrunk: true,
  }
  const actual = () => ({
    listed: compared(listed),
    opened: compared(opened),
    reclosed: layout(),
  })
  expect(actual()).toEqual({
    listed: shrunk,
    opened: shrunk,
    reclosed: closed,
  })
})

it.each([{ height: 500 }, { height: 800 }])(
  'keeps the title of a long item in view below the header at $height px',
  async ({ height }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(1024, height)
    await render({ pendingDescendantCards: manyCards }, height)

    await openLongItem()
    const measure = () => {
      const item = find('.pending-card-item').getBoundingClientRect()
      const title = find(
        '.pending-card-item-heading > strong',
      ).getBoundingClientRect()
      return {
        belowHeader:
          item.top >=
          find('.conversation-header').getBoundingClientRect().bottom,
        titleShown: title.top >= item.top && title.bottom <= item.bottom,
        scrolled: find('.pending-card-item').scrollTop > 0,
      }
    }
    act(() => {
      find('.pending-card-item').scrollTop = 0
    })
    await nextFrames()
    const atOpen = measure()
    act(() => {
      const item = find('.pending-card-item')
      item.scrollTop = item.scrollHeight
    })
    await nextFrames()
    const states = () => [atOpen, measure()]

    expect(states()).toEqual([
      { belowHeader: true, titleShown: true, scrolled: false },
      { belowHeader: true, titleShown: true, scrolled: true },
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
  await pressLine()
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

it('keeps only the title and the card while a phone comment is typed', async () => {
  await render({
    pendingDescendantCards: [1, 2].map((seq) => todo(seq)),
    isMobile: true,
  })
  await openItem(0)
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
      titles: visible('.pending-card-item-heading > strong').map(
        (title) => title.textContent,
      ),
      back: visible('.pending-cards-back').length,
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
      titles: ['Sample to-do 1'],
      back: 0,
      line: 0,
      composer: 0,
      focused: true,
      comment: 'Sample note',
    },
    {
      titles: ['Sample to-do 1'],
      back: 1,
      line: 1,
      composer: 1,
      focused: false,
      comment: 'Sample note',
    },
  ])
})

it('keeps the phone line where it is while the list and an item open and close', async () => {
  await render({
    pendingDescendantCards: [1, 2, 3].map((seq) => todo(seq)),
    isMobile: true,
  })
  const tops = [top('.pending-cards-line')]
  for (const target of [
    () => find('.pending-cards-line'),
    () => row(0),
    () => find('.pending-cards-back'),
    () => row(0),
    () => find('.pending-cards-line'),
  ]) {
    await press(target())
    tops.push(top('.pending-cards-line'))
  }

  expect(tops).toEqual(Array<number | undefined>(6).fill(tops[0]))
})

it('grows the list to 198 px and an item to 580 px on a tall screen', async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(1024, 1000)
  await render({ pendingDescendantCards: manyCards }, 1000)
  const height = (selector: string) =>
    find(selector).getBoundingClientRect().height

  await pressLine()
  const list = height('.pending-cards-list')
  await press(row(-1))
  await press(find('.pending-card-item .collapsible-text__toggle'))

  const actual = () => ({ list, item: height('.pending-card-item') })
  expect(actual()).toEqual({ list: 198, item: 580 })
})

it('keeps the phone comment field in view when the keyboard takes room', async () => {
  const props = { pendingDescendantCards: manyCards, isMobile: true }
  await render(props, 800)
  await openLongItem()
  act(() => {
    find('.chat-todo-comment').focus()
  })
  await nextFrames()
  await render(props, 350)

  const fieldInView = () => {
    const item = find('.pending-card-item').getBoundingClientRect()
    const field = find('.chat-todo-comment').getBoundingClientRect()
    return {
      inView: field.top >= item.top && field.bottom <= item.bottom,
      scrolled: find('.pending-card-item').scrollTop > 0,
    }
  }
  expect(fieldInView()).toEqual({ inView: true, scrolled: true })
})
