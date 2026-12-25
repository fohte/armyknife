import '#index.css'

import { act, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { renderConversationMessage } from '#components/conversation-message'
import { ConversationPaneView } from '#components/conversation-pane-view'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { formatMessageTime } from '#components/message-time'
import { PeerMessage } from '#components/peer-message'
import { longPeerSessionTitle } from '#components/peer-message-fixtures.test'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import { getImageLightboxState } from '#image-lightbox-state.test'
import type { ReferenceEntry } from '#reference-store'
import {
  createReferencedSessionStore,
  ReferencedSessionsContext,
} from '#referenced-sessions'
import type { ChatItem, Session, SessionLinkTarget } from '#types'

type PeerItem = Extract<ChatItem, { type: 'peer' }>

let container: HTMLDivElement
let root: Root | null = null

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

function render(children: ReactNode) {
  root ??= createRoot(container)
  act(() => {
    root?.render(children)
  })
}

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

const linkedSession: SessionLinkTarget = {
  id: 'fixture-peer-session',
  title: 'Build verification',
  task: null,
  repo: 'example/project',
}

const sessionId = '44444444-4444-4444-8444-444444444444'

function peer(overrides: Partial<PeerItem> = {}): PeerItem {
  return {
    type: 'peer',
    direction: 'from',
    session_id: linkedSession.id,
    content: [{ type: 'text', text: 'A fictional peer message.' }],
    ...overrides,
  }
}

function renderPeer(
  message: PeerItem,
  {
    sessions = [linkedSession],
    isMobile = false,
    onSelectSession = () => undefined,
    now,
  }: {
    sessions?: readonly SessionLinkTarget[]
    isMobile?: boolean
    onSelectSession?: (id: string) => void
    now?: Date
  } = {},
) {
  render(
    <MarkdownSessionLinksProvider
      sessions={sessions}
      isMobile={isMobile}
      onSelectSession={onSelectSession}
    >
      <PeerMessage message={message} {...(now === undefined ? {} : { now })} />
    </MarkdownSessionLinksProvider>,
  )
}

function toggle() {
  return requireElement(
    container.querySelector<HTMLButtonElement>('.chat-peer-toggle'),
  )
}

async function pressToggle() {
  await act(async () => userEvent.click(toggle()))
}

const textOf = (selector: string) =>
  container.querySelector(selector)?.textContent ?? null

function shown() {
  return {
    direction: textOf('.chat-peer-direction'),
    partner: textOf('.chat-peer-partner'),
    firstLine: textOf('.chat-peer-first'),
    toggle: toggle().textContent,
    dateTime: container.querySelector('time')?.getAttribute('dateTime') ?? null,
    label: toggle().getAttribute('aria-label'),
    expanded: toggle().getAttribute('aria-expanded'),
    body: textOf('.chat-peer-content'),
  }
}

const timestamp = '2026-06-01T12:00:00Z'
const now = new Date(2026, 5, 2, 0, 3)
const time = formatMessageTime(timestamp, now) ?? 'invalid timestamp'

it.each([
  {
    name: 'a sent message',
    message: peer({ direction: 'to', timestamp }),
    expected: {
      direction: 'To',
      toggle: `${time}▸`,
      label: `Show the full message, ${time}`,
    },
  },
  {
    name: 'a received message',
    message: peer({ timestamp }),
    expected: {
      direction: 'From',
      toggle: `${time}▸`,
      label: `Show the full message, ${time}`,
    },
  },
  {
    name: 'a message that was not sent',
    message: peer({ direction: 'to', timestamp, failed: true }),
    expected: {
      direction: 'To',
      toggle: `Failed${time}▸`,
      label: `Show the full message, Failed, ${time}`,
    },
  },
])('folds $name into one row', ({ message, expected }) => {
  renderPeer(message, { now })

  expect(shown()).toEqual({
    ...expected,
    partner: 'Build verification',
    firstLine: 'A fictional peer message.',
    dateTime: timestamp,
    expanded: 'false',
    body: null,
  })
})

it('opens the full message and closes it again', async () => {
  renderPeer(
    peer({ content: [{ type: 'text', text: 'First line.\n\nSecond line.' }] }),
  )
  const state = () => ({
    expanded: toggle().getAttribute('aria-expanded'),
    toggle: toggle().textContent,
    firstLine: textOf('.chat-peer-first'),
    paragraphs: Array.from(
      container.querySelectorAll('.chat-peer-content p'),
      (paragraph) => paragraph.textContent,
    ),
  })

  await pressToggle()
  const opened = state()
  await pressToggle()

  const getActual = () => ({ opened, closed: state() })
  expect(getActual()).toEqual({
    opened: {
      expanded: 'true',
      toggle: '▾',
      firstLine: 'First line.',
      paragraphs: ['First line.', 'Second line.'],
    },
    closed: {
      expanded: 'false',
      toggle: '▸',
      firstLine: 'First line.',
      paragraphs: [],
    },
  })
})

it.each<{
  name: string
  content: PeerItem['content']
  expected: { text: string; bold: string | null }
}>([
  {
    name: 'skipping tag lines and empty lines, without the heading marks',
    content: [
      {
        type: 'text',
        text: '<sample-report>\n\n## Build **result**\n\nDone.\n</sample-report>',
      },
    ],
    expected: { text: 'Build result', bold: 'result' },
  },
  {
    name: 'keeping block syntax other than headings as text',
    content: [{ type: 'text', text: '1. Check the sample' }],
    expected: { text: '1. Check the sample', bold: null },
  },
  {
    name: 'left empty for a message without text',
    content: [{ type: 'file', name: 'fixture-peer-layout.html' }],
    expected: { text: '', bold: null },
  },
])('shows the first line $name', ({ content, expected }) => {
  renderPeer(peer({ content }))

  const getActual = () => ({
    text: textOf('.chat-peer-first'),
    bold: textOf('.chat-peer-first strong'),
  })
  expect(getActual()).toEqual(expected)
})

it('opens the partner session from its link, not from the message', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  renderPeer(peer(), { onSelectSession })
  await pressToggle()

  await act(async () =>
    userEvent.click(
      requireElement(container.querySelector('.chat-peer-first')),
    ),
  )
  await act(async () =>
    userEvent.click(
      requireElement(container.querySelector('.chat-peer-content')),
    ),
  )
  const beforeLink = onSelectSession.mock.calls.length
  await act(async () =>
    userEvent.click(
      requireElement(container.querySelector('.chat-peer-partner a')),
    ),
  )

  const getActual = () => ({
    beforeLink,
    selected: onSelectSession.mock.calls,
  })
  expect(getActual()).toEqual({
    beforeLink: 0,
    selected: [[linkedSession.id]],
  })
})

it('shows the partner card in a sheet on a phone', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  renderPeer(peer(), { isMobile: true, onSelectSession })

  await act(async () =>
    userEvent.click(
      requireElement(container.querySelector('.chat-peer-partner a')),
    ),
  )

  const getActual = () => ({
    sheetOpen: document.querySelector('.reference-sheet') !== null,
    selected: onSelectSession.mock.calls,
  })
  expect(getActual()).toEqual({ sheetOpen: true, selected: [] })
})

function renderUnlisted(
  message: PeerItem,
  lookup: ReferenceEntry<Session> | undefined,
) {
  const request = vi.fn<(ids: readonly string[]) => void>()
  render(
    <ReferencedSessionsContext.Provider
      value={{
        store: {
          ...createReferencedSessionStore(),
          get: () => lookup,
          request,
        },
        open: () => undefined,
      }}
    >
      <MarkdownSessionLinksProvider sessions={[]}>
        <PeerMessage message={message} />
      </MarkdownSessionLinksProvider>
    </ReferencedSessionsContext.Provider>,
  )
  return {
    partner: textOf('.chat-peer-partner'),
    state:
      container
        .querySelector('.chat-peer-partner svg')
        ?.getAttribute('aria-label') ?? null,
    requested: request.mock.calls.flatMap(([ids]) => ids),
  }
}

it.each<{
  name: string
  message: PeerItem
  lookup: ReferenceEntry<Session> | undefined
  expected: ReturnType<typeof renderUnlisted>
}>([
  {
    name: 'the sent title while the session is looked up',
    message: peer({ session_id: sessionId, session_title: 'Sample partner' }),
    lookup: { status: 'loading' },
    expected: {
      partner: 'Sample partner',
      state: 'Session',
      requested: [sessionId],
    },
  },
  {
    name: 'the start of the ID after a failed lookup without a title',
    message: peer({ session_id: sessionId }),
    lookup: { status: 'failed' },
    expected: {
      partner: '44444444',
      state: 'Session',
      requested: [sessionId],
    },
  },
  {
    name: 'the sent title as text for a session with no record',
    message: peer({ session_id: sessionId, session_title: 'Sample partner' }),
    lookup: { status: 'missing' },
    expected: {
      partner: 'Sample partner',
      state: null,
      requested: [sessionId],
    },
  },
  {
    name: 'the whole ID as text for a session with no record or title',
    message: peer({ session_id: sessionId }),
    lookup: { status: 'missing' },
    expected: { partner: sessionId, state: null, requested: [sessionId] },
  },
  {
    name: 'armyknife without a lookup',
    message: peer({ session_id: 'unknown' }),
    lookup: undefined,
    expected: { partner: 'armyknife', state: null, requested: [] },
  },
])('names the partner with $name', ({ message, lookup, expected }) => {
  expect(renderUnlisted(message, lookup)).toEqual(expected)
})

it('keeps a failed message to an ended session within 390px', () => {
  container.style.width = '390px'
  const longLine = 'A fictional sample line that does not fit. '.repeat(5)
  const message = peer({
    direction: 'to',
    failed: true,
    timestamp,
    content: [{ type: 'text', text: longLine }],
  })
  renderPeer(message, {
    sessions: [
      {
        ...linkedSession,
        title: longPeerSessionTitle,
        isEnded: true,
        endedAt: null,
      },
    ],
    isMobile: true,
    now,
  })

  const row = requireElement(container.querySelector('.chat-peer-row'))
  const partner = requireElement(
    container.querySelector<HTMLElement>('.chat-peer-partner'),
  )
  const first = requireElement(
    container.querySelector<HTMLElement>('.chat-peer-first'),
  )
  const button = toggle()
  const getActual = () => ({
    state: partner.querySelector('svg')?.getAttribute('aria-label'),
    rowHeight: Math.round(row.getBoundingClientRect().height),
    titleEllipsized: partner.scrollWidth > partner.clientWidth,
    firstLineHeight: Math.round(first.getBoundingClientRect().height),
    firstLineEllipsized: first.scrollWidth > first.clientWidth,
    toggle: button.textContent,
    toggleClipped: button.scrollWidth > button.clientWidth,
    toggleInside:
      button.getBoundingClientRect().right <= row.getBoundingClientRect().right,
  })
  expect(getActual()).toEqual({
    state: 'Closed',
    rowHeight: 44,
    titleEllipsized: true,
    firstLineHeight: 20,
    firstLineEllipsized: true,
    toggle: `Failed${time}▸`,
    toggleClipped: false,
    toggleInside: true,
  })
})

it.each([
  { name: 'a desktop', isMobile: false, expected: 2 },
  { name: 'a phone', isMobile: true, expected: 10 },
])(
  'sets the opened message below its row on $name',
  async ({ isMobile, expected }) => {
    renderPeer(peer(), { isMobile })
    await pressToggle()

    const bounds = (selector: string) =>
      requireElement(container.querySelector(selector)).getBoundingClientRect()
    expect(
      Math.round(
        bounds('.chat-peer-content').top - bounds('.chat-peer-row').bottom,
      ),
    ).toBe(expected)
  },
)

it.each([
  { name: 'a desktop', isMobile: false, expected: [0, 0, 14] },
  { name: 'a phone', isMobile: true, expected: [8, 8, 14] },
])('spaces consecutive peer messages on $name', ({ isMobile, expected }) => {
  render(
    <MarkdownSessionLinksProvider
      sessions={[linkedSession]}
      isMobile={isMobile}
    >
      <ConversationPaneView
        session={sessionWaitingForCritReview('fixture-session')}
        messages={[
          peer({ direction: 'to' }),
          peer(),
          peer({ direction: 'to' }),
          { type: 'user', text: 'Check the sample result.' },
        ]}
        actions={null}
        loading={false}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
        isMobile={isMobile}
      />
    </MarkdownSessionLinksProvider>,
  )

  const gaps = Array.from(
    container.querySelectorAll('.chat-peer-message'),
    (row) =>
      Math.round(
        requireElement(row.nextElementSibling).getBoundingClientRect().top -
          row.getBoundingClientRect().bottom,
      ),
  )
  expect(gaps).toEqual(expected)
})

const image = {
  type: 'image',
  source: 'data:image/png;base64,AA==',
  available: true,
} as const

it('loads an opened image lazily and enlarges it', async () => {
  renderPeer(peer({ content: [image] }))
  await pressToggle()
  const attributes = () => {
    const element = container.querySelector('img')
    return {
      loading: element?.getAttribute('loading'),
      decoding: element?.getAttribute('decoding'),
    }
  }

  await act(async () =>
    userEvent.click(
      requireElement(
        container.querySelector('button[aria-label="Enlarge Attached image"]'),
      ),
    ),
  )

  const getActual = () => ({
    attributes: attributes(),
    lightbox: getImageLightboxState(),
  })
  expect(getActual()).toEqual({
    attributes: { loading: 'lazy', decoding: 'async' },
    lightbox: { open: true, isModal: true, imageAlt: 'Attached image' },
  })
})

it('keeps Markdown block spacing in an opened message', async () => {
  renderPeer(
    peer({
      content: [
        {
          type: 'text',
          text: '<delegation-update>\nA summary.\n\n- First item\n- Second item\n</delegation-update>',
        },
      ],
    }),
  )
  await pressToggle()

  const markdown = requireElement(
    container.querySelector<HTMLElement>('.chat-peer-text'),
  )
  const blocks = Array.from(markdown.children)
  const blockGaps = blocks
    .slice(1)
    .map((block, index) =>
      Math.round(
        block.getBoundingClientRect().top -
          requireElement(blocks[index] ?? null).getBoundingClientRect().bottom,
      ),
    )

  const getActual = () => ({
    blockGaps,
    blockTags: blocks.map((block) => block.tagName),
  })
  expect(getActual()).toEqual({
    blockGaps: [12, 12],
    blockTags: ['H2', 'P', 'UL'],
  })
})

it('offers no command to run in an opened message', async () => {
  render(
    <MarkdownCommandContextProvider
      sessionId="sample-session"
      sessionTitle="Sample"
    >
      {renderConversationMessage({
        actions: null,
        actionsReady: true,
        isMobile: false,
        message: peer({
          content: [
            {
              type: 'text',
              text: '```sh\necho sample\n```\n\nRun `! echo inline`.',
            },
          ],
        }),
        pendingAction: null,
        openInTerminalStatus: null,
        onAction: () => Promise.resolve(true),
        onOpenInTerminal: () => undefined,
        onSelectSession: () => undefined,
        sessionEngine: 'claude',
        sessionId: 'sample-session',
      })}
    </MarkdownCommandContextProvider>,
  )
  await pressToggle()

  const getActual = () => ({
    run: container.querySelectorAll('.code-block-run-button').length,
    inline: container.querySelectorAll('.command-code').length,
  })
  expect(getActual()).toEqual({ run: 0, inline: 0 })
})
