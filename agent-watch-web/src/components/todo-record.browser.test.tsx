import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { cardKey } from '#card-references'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { formatMessageTime } from '#components/message-time'
import { TodoRecord } from '#components/todo-record'
import {
  createReferencedItemStores,
  type ReferencedCard,
  ReferencedItemsContext,
} from '#referenced-items'
import type { ChatItem, TodoResolutionRecord } from '#types'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.style.width = '600px'
  document.body.append(container)
})

afterEach(() => {
  unmount()
  container.remove()
  vi.unstubAllGlobals()
})

function unmount() {
  if (root !== null) act(() => root?.unmount())
  root = null
}

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

type EventMessage = Extract<ChatItem, { type: 'event' }>

function render(message: Partial<EventMessage>, { found = true } = {}) {
  const stores = createReferencedItemStores()
  const card: { status: 'found'; value: ReferencedCard } = {
    status: 'found',
    value: { reference: 'todo-3', title: 'Sample', state: 'done' },
  }
  const missing = { status: 'missing' as const }
  const items = {
    ...stores,
    cards: { ...stores.cards, get: () => (found ? card : missing) },
  }
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <ReferencedItemsContext.Provider value={items}>
        {/* The timeline offers commands to every message it holds. */}
        <MarkdownCommandContextProvider
          sessionId="sample-session"
          sessionTitle="Sample"
        >
          <ConversationMessageRow
            actions={null}
            actionsReady={true}
            isMobile={false}
            message={{
              type: 'event',
              kind: 'armyknife',
              text: 'A fictional event.',
              failed: false,
              ...message,
            }}
            pendingAction={null}
            openInTerminalStatus={null}
            onAction={() => Promise.resolve(true)}
            onOpenInTerminal={() => undefined}
            onSelectSession={() => undefined}
            sessionEngine="claude"
            sessionId="sample-session"
          />
        </MarkdownCommandContextProvider>
      </ReferencedItemsContext.Provider>,
    )
  })
}

const todo = (
  overrides: Partial<TodoResolutionRecord> = {},
): TodoResolutionRecord => ({
  seq: 3,
  title: 'Restart the server. Then check `app.log`.',
  resolution: 'rejected',
  comment: null,
  ...overrides,
})

const image = (name: string) => `![${name}](/api/images/sample~image~${name})`

const numbered = (count: number) =>
  Array.from({ length: count }, (_, index) => `line ${String(index + 1)}`).join(
    '\n',
  )

const sources = (selector: string) =>
  Array.from(container.querySelectorAll(selector), (element) =>
    element.getAttribute('src'),
  )

const toggle = () =>
  container.querySelector<HTMLButtonElement>('.folded-user-text-toggle')

function view() {
  const button = toggle()
  return {
    strip: container.querySelector('.chat-todo-record-strip')?.textContent,
    links: Array.from(container.querySelectorAll('a'), (link) => ({
      href: link.getAttribute('href'),
      text: link.textContent,
    })),
    comment:
      container.querySelector('.folded-user-text-clip')?.textContent ?? null,
    commentImages: sources('.folded-user-text-clip img'),
    images: sources('.chat-todo-record-images img'),
    button: button?.checkVisibility() === true ? button.textContent : null,
  }
}

const title = 'Restart the server. Then check app.log.'
const link = {
  href: '?session=sample-session&message=todo-3',
  text: `todo-3 ${title}`,
}
const bare = {
  strip: `Rejected todo-3 ${title}`,
  links: [link],
  comment: null,
  commentImages: [],
  images: [],
  button: null,
}

it.each([
  { name: 'rejected', resolution: 'rejected' as const, word: 'Rejected' },
  { name: 'done', resolution: 'completed' as const, word: 'Done' },
])('links the to-do of a $name answer', ({ resolution, word }) => {
  render({ todo: todo({ resolution }) })

  expect(view()).toEqual({ ...bare, strip: `${word} todo-3 ${title}` })
})

it('keeps the title of a to-do without a record', () => {
  render({ todo: todo() }, { found: false })

  expect(view()).toEqual({ ...bare, links: [] })
})

it('shows trailing images below the text and keeps others in it', () => {
  render({
    todo: todo({
      comment: `Before.\n${image('a.png')}\nAfter.\n\n${image('b.png')}\n${image('c.png')}`,
    }),
  })

  expect(view()).toEqual({
    ...bare,
    comment: 'Before.\n\nAfter.',
    commentImages: ['/api/images/sample~image~a.png'],
    images: [
      '/api/images/sample~image~b.png',
      '/api/images/sample~image~c.png',
    ],
  })
})

// The names with their places: what precedes the list and the space around each.
function fileRows() {
  return Array.from(
    container.querySelectorAll('.chat-todo-record-files li'),
    (row) => {
      const list = requireElement(row.parentElement)
      const style = getComputedStyle(row)
      return {
        name: row.textContent,
        after: list.previousElementSibling?.className ?? null,
        spaceAbove:
          row === list.firstElementChild
            ? getComputedStyle(list).paddingTop
            : style.paddingTop,
        padding: `${style.paddingRight} ${style.paddingBottom} ${style.paddingLeft}`,
      }
    },
  )
}

const fileRow = (name: string, after: string | null, spaceAbove: string) => ({
  name,
  after,
  spaceAbove,
  padding: '14px 10px 14px',
})

it.each([
  { name: 'the strip', seq: 40, comment: null, after: null, space: '10px' },
  {
    name: 'a comment',
    seq: 41,
    comment: 'Short.',
    after: 'folded-user-text',
    space: '0px',
  },
  {
    name: 'a folded comment',
    seq: 42,
    comment: numbered(13),
    after: 'folded-user-text',
    space: '10px',
  },
  {
    name: 'an image',
    seq: 43,
    comment: `${numbered(13)}\n\n${image('a.png')}`,
    after: 'chat-todo-record-images',
    space: '0px',
  },
])('lists the files in order below $name', ({ seq, comment, after, space }) => {
  render({ todo: todo({ seq, comment }), files: ['b.csv', 'a.txt'] })

  expect(fileRows()).toEqual([
    fileRow('b.csv', after, space),
    fileRow('a.txt', after, '0px'),
  ])
})

it('keeps the space below the fold button of an opened comment', () => {
  render({
    todo: todo({ seq: 44, comment: numbered(13) }),
    files: ['sample.csv'],
  })
  act(() => toggle()?.click())

  expect(fileRows()).toEqual([
    fileRow('sample.csv', 'folded-user-text', '10px'),
  ])
})

it('shows a comment of images alone without a text', () => {
  render({ todo: todo({ comment: image('a.png') }) })

  expect(view()).toEqual({
    ...bare,
    images: ['/api/images/sample~image~a.png'],
  })
})

it('offers no command of the comment to run', () => {
  render({ todo: todo({ comment: '```bash\nls\n```' }) })

  expect(
    Array.from(container.querySelectorAll('button'), (button) =>
      button.textContent.trim(),
    ).filter((text) => text === 'Run'),
  ).toEqual([])
})

it.each([
  { name: '12 lines', seq: 12, count: 12, button: null },
  { name: '13 lines', seq: 13, count: 13, button: '▸Show all 13 lines' },
])('folds a comment past 12 lines of text: $name', ({ seq, count, button }) => {
  render({
    todo: todo({ seq, comment: `${numbered(count)}\n\n${image('a.png')}` }),
  })
  const reference = `todo-${String(seq)}`

  expect(view()).toEqual({
    ...bare,
    strip: `Rejected ${reference} ${title}`,
    links: [
      {
        href: `?session=sample-session&message=${reference}`,
        text: `${reference} ${title}`,
      },
    ],
    comment: numbered(count),
    images: ['/api/images/sample~image~a.png'],
    button,
  })
})

it('keeps a comment open across unmounts and folds it in view', () => {
  const message = { todo: todo({ seq: 20, comment: numbered(30) }) }
  render(message)
  act(() => toggle()?.click())
  unmount()
  container.className = 'conversation-scroll'
  container.style.height = '100px'
  container.style.overflowY = 'auto'
  render(message)
  const reopened = view().button

  container.scrollTop = container.scrollHeight
  act(() => toggle()?.click())
  const record = requireElement(container.querySelector('.chat-todo-record'))

  expect(afterFold(reopened, record)).toEqual({
    reopened: '▾Show less',
    folded: '▸Show all 30 lines',
    hiddenAbove: 0,
  })
})

function afterFold(reopened: string | null, record: Element) {
  const top =
    record.getBoundingClientRect().top - container.getBoundingClientRect().top
  return {
    reopened,
    folded: view().button,
    hiddenAbove: Math.min(0, Math.round(top)),
  }
}

function eventLine() {
  const line = requireElement(container.querySelector('.chat-event'))
  return {
    wraps: line.getAttribute('data-todo-answer'),
    text: line.querySelector('.chat-event-text')?.textContent,
  }
}

it('looks up the to-do that the strip names', () => {
  const items = createReferencedItemStores()
  const request = vi.fn()
  act(() => {
    root = createRoot(container)
    root.render(
      <ReferencedItemsContext.Provider
        value={{ ...items, cards: { ...items.cards, request } }}
      >
        <MarkdownSessionLinksProvider sessions={[]} isMobile={false}>
          <TodoRecord todo={todo()} sessionId="sample-session" />
        </MarkdownSessionLinksProvider>
      </ReferencedItemsContext.Provider>,
    )
  })

  expect(request.mock.calls).toEqual([[[cardKey('sample-session', 'todo', 3)]]])
})

it.each([
  {
    name: 'a rejection',
    text: 'The user rejected the to-do: Remove the queue. Not now.',
    expected: 'true',
  },
  {
    name: 'a completion',
    text: 'The user marked the to-do as done: Remove the queue.',
    expected: 'true',
  },
  {
    name: 'another event',
    text: 'The user withdrew the to-do: Remove the queue.',
    expected: null,
  },
])('wraps the whole record of $name', ({ text, expected }) => {
  const timestamp = '2030-05-02T10:00:00.000Z'
  render({ text, timestamp })
  // A line that wraps has its time inside the text.
  const time =
    expected === null ? '' : ` · ${String(formatMessageTime(timestamp))}`

  expect(eventLine()).toEqual({ wraps: expected, text: `${text}${time}` })
})
