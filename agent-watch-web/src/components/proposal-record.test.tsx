import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import { cardKey } from '#card-references'
import { ConversationPane } from '#components/conversation-pane'
import { formatMessageTime } from '#components/message-time'
import { SessionConversationCacheProvider } from '#components/session-conversation-cache'
import { ProposalRecord } from '#components/todo-record'
import {
  createReferencedItemStores,
  type ReferencedCard,
  ReferencedItemsContext,
} from '#referenced-items'
import { SessionOperationProvider } from '#session-operation-context'
import type {
  ChatItem,
  ProposalAnswerRecord,
  Session,
  SessionActions,
} from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: null,
  title: 'Sample task',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  activityStatus: 'working',
}

const actions: SessionActions = {
  message: true,
  answerQuestion: false,
  permission: { approve: false, reject: false },
  interrupt: false,
  openInTerminal: true,
  rewind: true,
}

const timestamp = '2026-01-02T03:04:05Z'

const sent = [
  'proposal-4 Pick a format chose Format **A**',
  '',
  'Keep it simple.',
  '',
  '- a list item',
  '',
  'Attached file(s):',
  '- /fixture/00000000-0000-4000-8000-000000000001~file~sample.csv',
].join('\n')

const proposalAnswer: ProposalAnswerRecord = {
  seq: 4,
  title: 'Pick a format',
  choice: 'Format **A**',
  comment: 'Keep it simple.\n\n- a list item',
  files: ['sample.csv'],
}

const answered: ChatItem = {
  type: 'user',
  id: 'answer',
  rewindId: 'answer',
  text: sent,
  timestamp,
  proposalAnswer,
}

const around = (message: ChatItem): ChatItem[] => [
  { type: 'user', id: 'earlier', text: 'Suggest a format.' },
  { type: 'assistant', text: 'Two formats work.' },
  message,
  { type: 'assistant', text: 'Format A it is.' },
]

class SilentEventSource {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('EventSource', SilentEventSource)
  window.localStorage.clear()
  container = document.createElement('div')
  container.style.cssText =
    'display:flex;flex-direction:column;width:800px;height:800px'
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

async function waitFor(condition: () => boolean) {
  const deadline = Date.now() + 1000
  while (!condition() && Date.now() < deadline) {
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 10))
    })
  }
}

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`${selector} was not rendered`)
  return element
}

async function renderPane(
  messages: ChatItem[],
  messageImageSources: Record<string, Record<string, string>> = {},
) {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) => {
      const url = input instanceof Request ? input.url : String(input)
      const body = url.includes('/messages?')
        ? {
            messages,
            backgroundTasks: [],
            start: 0,
            total: messages.length,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            messageImageSources,
          }
        : url.endsWith('/actions')
          ? actions
          : {}
      return Promise.resolve(
        new Response(JSON.stringify(body), {
          headers: { 'Content-Type': 'application/json' },
        }),
      )
    }),
  )
  root = createRoot(container)
  act(() =>
    root?.render(
      <AsyncActionFeedbackProvider>
        <SessionConversationCacheProvider>
          <SessionOperationProvider>
            <ConversationPane
              session={session}
              shouldSkipSessionTreeFetch
              initialSessionTree={[]}
              refreshKey={0}
              sessionTreeRefreshKey={0}
              onSelectSession={() => undefined}
            />
          </SessionOperationProvider>
        </SessionConversationCacheProvider>
      </AsyncActionFeedbackProvider>,
    ),
  )
  await waitFor(() => container.textContent.includes('Format A it is.'))
}

const texts = (element: Element, selector: string) =>
  Array.from(element.querySelectorAll(selector), (found) => found.textContent)

const text = (element: Element, selector: string) =>
  element.querySelector(selector)?.textContent ?? null

function timeline() {
  return Array.from(
    container.querySelectorAll(
      '.conversation-scroll .chat-assistant-message, .conversation-scroll .chat-user-group',
    ),
    (item) => {
      const record = item.querySelector('.chat-todo-record')
      if (record === null) {
        return {
          name: text(item, '.chat-from'),
          paragraphs: texts(item, 'p'),
        }
      }
      return {
        name: text(item, '.chat-from'),
        word: text(record, '.chat-todo-record-word'),
        link: text(record, '.chat-todo-record-title'),
        choice: text(record, '.chat-todo-record-choice'),
        time: text(record, '.chat-todo-record-strip > time'),
        comment: texts(record, '.folded-user-text-clip :is(p, li)'),
        files: texts(record, '.chat-todo-record-files li'),
      }
    },
  )
}

const before = [
  { name: 'You', paragraphs: ['Suggest a format.'] },
  { name: null, paragraphs: ['Two formats work.'] },
]
const after = { name: null, paragraphs: ['Format A it is.'] }

it('shows a read answer as a record where it was given', async () => {
  await renderPane(around(answered))

  expect(timeline()).toEqual([
    ...before,
    {
      name: null,
      word: 'Chose',
      link: 'proposal-4 Pick a format',
      choice: 'Format **A**',
      time: formatMessageTime(timestamp),
      comment: ['Keep it simple.', 'a list item'],
      files: ['sample.csv'],
    },
    after,
  ])
})

it('shows the images of a comment from the sources the server gives', async () => {
  const comment = '![shot.png](/fixture/shot.png)'

  await renderPane(
    around({ ...answered, proposalAnswer: { ...proposalAnswer, comment } }),
    { '2': { '/fixture/shot.png': '/api/images/fixture-shot.png' } },
  )

  expect(
    Array.from(container.querySelectorAll('.chat-todo-record img'), (image) =>
      image.getAttribute('src'),
    ),
  ).toEqual(['/api/images/fixture-shot.png'])
})

it('keeps the bubble of an answer that is not read yet', async () => {
  const queued = {
    type: 'queued_user' as const,
    content: [{ type: 'text' as const, text: 'proposal-4 is not read yet.' }],
    proposalAnswer,
  }

  await renderPane(around(queued))

  expect(timeline()).toEqual([
    ...before,
    { name: 'You · Queued', paragraphs: ['proposal-4 is not read yet.'] },
    after,
  ])
})

it('copies the whole text that was sent', async () => {
  const writeText = vi.fn(() => Promise.resolve())
  vi.stubGlobal('navigator', { clipboard: { writeText } })
  await renderPane(around(answered))

  await act(async () => {
    find('[data-message-id="answer"] [aria-label="Copy text"]').click()
    await Promise.resolve()
  })

  expect(writeText.mock.calls).toEqual([[sent]])
})

it('stops at a record when moving between your messages', async () => {
  await renderPane(around(answered))

  await act(async () => userEvent.keyboard('{Alt>}{ArrowDown}{/Alt}'))
  await waitFor(
    () => container.querySelector('[data-own-message-highlighted]') !== null,
  )

  expect(
    Array.from(
      container.querySelectorAll('[data-own-message-highlighted]'),
      (element) => element.getAttribute('data-message-id'),
    ),
  ).toEqual(['answer'])
})

it.each([
  { name: 'a chosen option', choice: 'Format A', word: 'Chose' },
  { name: 'no option that fits', choice: null, word: 'None fit' },
])('links to the proposal above $name', ({ choice, word }) => {
  const stores = createReferencedItemStores()
  const card: { status: 'found'; value: ReferencedCard } = {
    status: 'found',
    value: {
      reference: cardKey(session.id, 'proposal', 4),
      title: 'Pick a format',
      state: 'answered',
    },
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReferencedItemsContext.Provider
        value={{ ...stores, cards: { ...stores.cards, get: () => card } }}
      >
        <ProposalRecord
          answer={{ seq: 4, title: 'Pick a format', choice, comment: null }}
          sessionId={session.id}
        />
      </ReferencedItemsContext.Provider>,
    ),
  )

  const actual = () => ({
    strip: text(container, '.chat-todo-record-strip'),
    links: Array.from(container.querySelectorAll('a'), (link) =>
      link.getAttribute('href'),
    ),
    body: text(container, '.chat-todo-record-body'),
  })
  expect(actual()).toEqual({
    strip: `${word} proposal-4 Pick a format${choice ?? ''}`,
    links: ['?session=sample-session&message=proposal-4'],
    body: null,
  })
})
