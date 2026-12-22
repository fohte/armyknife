import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { formatMessageTime } from '#components/message-time'
import { PeerMessage } from '#components/peer-message'
import { longPeerSessionTitle } from '#components/peer-message-fixtures.test'
import { getImageLightboxState } from '#image-lightbox-state.test'
import type { ChatItem, SessionLinkTarget } from '#types'

let container: HTMLDivElement
let root: Root | null = null

function imageAttributes() {
  const image = container.querySelector('img')
  return {
    loading: image?.getAttribute('loading'),
    decoding: image?.getAttribute('decoding'),
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows the send time in the peer card header', () => {
  root = createRoot(container)
  const timestamp = '2026-06-01T12:00:00Z'
  const now = new Date(2026, 5, 2, 0, 3)
  const localTime = formatMessageTime(timestamp, now) ?? 'invalid timestamp'
  act(() => {
    root?.render(
      <PeerMessage
        message={{
          type: 'peer',
          direction: 'to',
          session_id: 'fixture-peer-session',
          session_title: 'Fixture peer',
          timestamp,
          content: [{ type: 'text', text: 'A fictional peer message.' }],
        }}
        onSelectSession={() => undefined}
        now={now}
      />,
    )
  })

  const getActual = () => ({
    label: container.querySelector('.chat-peer-label')?.textContent ?? null,
    time: container.querySelector('time')?.textContent ?? null,
    dateTime: container.querySelector('time')?.getAttribute('dateTime') ?? null,
  })
  expect(getActual()).toEqual({
    label: `TOSENTFixture peer (ended)${localTime}`,
    time: localTime,
    dateTime: timestamp,
  })
})

const linkedLongSession: SessionLinkTarget = {
  id: 'fixture-linked-peer-session',
  title: longPeerSessionTitle,
  task: null,
  repo: 'example/project',
}

it.each([
  {
    name: 'linked destination',
    direction: 'to',
    sessionId: linkedLongSession.id,
    sessions: [linkedLongSession],
    sessionTitle: undefined,
    expectedTitle: longPeerSessionTitle,
    expectedLabelHeight: 32,
  },
  {
    name: 'untracked destination',
    direction: 'to',
    sessionId: 'fixture-untracked-peer-session',
    sessions: [],
    sessionTitle: longPeerSessionTitle,
    expectedTitle: `${longPeerSessionTitle} (ended)`,
    expectedLabelHeight: 32,
  },
  {
    name: 'incoming source',
    direction: 'from',
    sessionId: linkedLongSession.id,
    sessions: [linkedLongSession],
    sessionTitle: undefined,
    expectedTitle: longPeerSessionTitle,
    expectedLabelHeight: 31,
  },
] as const)(
  'keeps a long peer session name on one line for a $name at 390px',
  ({
    direction,
    sessionId,
    sessions,
    sessionTitle,
    expectedTitle,
    expectedLabelHeight,
  }) => {
    container.style.width = '390px'
    root = createRoot(container)
    const timestamp = '2026-06-01T12:00:00Z'
    act(() => {
      root?.render(
        <MarkdownSessionLinksProvider sessions={sessions}>
          <PeerMessage
            message={{
              type: 'peer',
              direction,
              session_id: sessionId,
              ...(sessionTitle === undefined
                ? {}
                : { session_title: sessionTitle }),
              timestamp,
              content: [{ type: 'text', text: 'A fictional peer message.' }],
            }}
            onSelectSession={() => undefined}
            now={new Date(2026, 5, 2, 0, 3)}
          />
        </MarkdownSessionLinksProvider>,
      )
    })

    const label = container.querySelector<HTMLElement>('.chat-peer-label')
    const name = label?.querySelector<HTMLElement>(
      '.reference-link, .chat-peer-session-name',
    )
    const time = label?.querySelector('time')
    const labelBounds = label?.getBoundingClientRect()
    const timeBounds = time?.getBoundingClientRect()
    const nameStyles =
      name === null || name === undefined ? null : getComputedStyle(name)

    const getLayoutState = () => ({
      labelHeight:
        labelBounds === undefined ? null : Math.round(labelBounds.height),
      nameEllipsized:
        name !== null &&
        name !== undefined &&
        nameStyles !== null &&
        nameStyles.textOverflow === 'ellipsis' &&
        nameStyles.whiteSpace === 'nowrap' &&
        name.scrollWidth > name.clientWidth,
      nameTitle: name?.getAttribute('title') ?? null,
      timeVisible:
        timeBounds !== undefined &&
        labelBounds !== undefined &&
        timeBounds.width > 0 &&
        timeBounds.left >= labelBounds.left &&
        timeBounds.right <= labelBounds.right,
    })
    expect(getLayoutState()).toEqual({
      labelHeight: expectedLabelHeight,
      nameEllipsized: true,
      nameTitle: expectedTitle,
      timeVisible: true,
    })
  },
)

it('shows a failed result with its destination and message body', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <PeerMessage
        message={{
          type: 'peer',
          direction: 'to',
          session_id: 'fixture-target-session',
          content: [{ type: 'text', text: 'A fictional request body.' }],
          failed: true,
        }}
        onSelectSession={() => undefined}
      />,
    )
  })

  const getActual = () => ({
    className: container.querySelector('article')?.className,
    failed: container.querySelector('article')?.getAttribute('data-failed'),
    label: container.querySelector('.chat-peer-label')?.textContent,
    body: container.querySelector('.chat-peer-content')?.textContent,
  })
  expect(getActual()).toEqual({
    className: 'chat-peer-message chat-peer-message-to',
    failed: 'true',
    label: 'TOFAILEDfixture-target-session (ended)',
    body: 'A fictional request body.',
  })
})

it('loads peer images lazily and decodes them asynchronously', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <PeerMessage
        message={{
          type: 'peer',
          direction: 'from',
          session_id: 'unknown',
          content: [
            {
              type: 'image',
              source: 'data:image/png;base64,AA==',
              available: true,
            },
          ],
        }}
        onSelectSession={() => undefined}
      />,
    )
  })

  expect(imageAttributes()).toEqual({ loading: 'lazy', decoding: 'async' })
})

it('opens a peer image in the modal lightbox', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <PeerMessage
        message={{
          type: 'peer',
          direction: 'from',
          session_id: 'unknown',
          content: [
            {
              type: 'image',
              source: 'data:image/png;base64,AA==',
              available: true,
            },
          ],
        }}
        onSelectSession={() => undefined}
      />,
    )
  })

  const enlarge = container.querySelector<HTMLButtonElement>(
    'button[aria-label="Enlarge Attached image"]',
  )
  if (enlarge === null) throw new Error('Expected the peer image button')
  await act(async () => userEvent.click(enlarge))

  expect(getImageLightboxState()).toEqual({
    open: true,
    isModal: true,
    imageAlt: 'Attached image',
  })
})

it.each([
  { key: 'Enter', input: '{Enter}' },
  { key: 'Space', input: '{Space}' },
])(
  'opens a peer image with $key without selecting its session',
  async ({ input }) => {
    root = createRoot(container)
    const onSelectSession = vi.fn<(id: string) => void>()
    act(() => {
      root?.render(
        <MarkdownSessionLinksProvider
          sessions={[{ id: 'fixture-peer-session', repo: '', task: null }]}
        >
          <PeerMessage
            message={{
              type: 'peer',
              direction: 'from',
              session_id: 'fixture-peer-session',
              content: [
                {
                  type: 'image',
                  source: 'data:image/png;base64,AA==',
                  available: true,
                },
              ],
            }}
            onSelectSession={onSelectSession}
          />
        </MarkdownSessionLinksProvider>,
      )
    })

    const enlarge = container.querySelector<HTMLButtonElement>(
      'button[aria-label="Enlarge Attached image"]',
    )
    if (enlarge === null) throw new Error('Expected the peer image button')
    enlarge.focus()
    await act(async () => userEvent.keyboard(input))

    const getActual = () => ({
      lightbox: getImageLightboxState(),
      selectedIds: onSelectSession.mock.calls.map(([id]) => id),
    })
    expect(getActual()).toEqual({
      lightbox: {
        open: true,
        isModal: true,
        imageAlt: 'Attached image',
      },
      selectedIds: [],
    })
  },
)

it.each([
  {
    sessionId: 'fixture-untracked-session',
    sessionTitle: undefined,
    direction: 'to',
    label: 'TOSENTfixture-untracked-session (ended)',
  },
  {
    sessionId: 'fixture-parent-session',
    sessionTitle: 'Fixture parent',
    direction: 'from',
    label: 'FROMFixture parent (ended)',
  },
  {
    sessionId: 'unknown',
    sessionTitle: undefined,
    direction: 'from',
    label: 'FROMarmyknife',
  },
] as const)(
  'shows $label without a session card',
  ({ sessionId, sessionTitle, direction, label }) => {
    root = createRoot(container)
    const onSelectSession = vi.fn<(id: string) => void>()
    const message = {
      type: 'peer',
      direction,
      session_id: sessionId,
      ...(sessionTitle === undefined ? {} : { session_title: sessionTitle }),
      content: [{ type: 'text', text: 'A fictional peer message.' }],
    } satisfies Extract<ChatItem, { type: 'peer' }>

    act(() => {
      root?.render(
        <PeerMessage message={message} onSelectSession={onSelectSession} />,
      )
    })

    act(() => {
      container
        .querySelector('.chat-peer-content')
        ?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })

    const getActual = () => ({
      label: container.querySelector('.chat-peer-label')?.textContent ?? null,
      linkCount: container.querySelectorAll('.reference-link').length,
      card: document.querySelector('.reference-card')?.textContent ?? null,
      contentRole:
        container.querySelector('.chat-peer-content')?.getAttribute('role') ??
        null,
      contentClass: container.querySelector('.chat-peer-content')?.className,
      selectedIds: onSelectSession.mock.calls.map(([id]) => id),
    })
    expect(getActual()).toEqual({
      label,
      linkCount: 0,
      card: null,
      contentRole: null,
      contentClass: 'chat-peer-content chat-peer-content-unavailable',
      selectedIds: [],
    })
  },
)

it('keeps Markdown block spacing inside peer messages', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <PeerMessage
        message={{
          type: 'peer',
          direction: 'from',
          session_id: 'unknown',
          content: [
            {
              type: 'text',
              text: `<delegation-update>\nA summary.\n\n- First item\n- Second item\n</delegation-update>`,
            },
          ],
        }}
        onSelectSession={() => undefined}
      />,
    )
  })

  const markdown = container.querySelector('.chat-peer-text')
  if (!(markdown instanceof HTMLElement)) {
    throw new Error('Expected peer Markdown content to render')
  }
  const blocks = Array.from(markdown.children)
  const paragraph = markdown.querySelector('p')
  if (paragraph === null) throw new Error('Expected a Markdown paragraph')
  const blockGaps = blocks.slice(1).map((block, index) => {
    const previous = blocks[index]
    if (previous === undefined) throw new Error('Expected a preceding block')
    return Math.round(
      block.getBoundingClientRect().top -
        previous.getBoundingClientRect().bottom,
    )
  })

  const getActual = () => ({
    blockGaps,
    blockTags: blocks.map((block) => block.tagName),
    markdownWhiteSpace: getComputedStyle(markdown).whiteSpace,
    paragraphWhiteSpace: getComputedStyle(paragraph).whiteSpace,
  })
  expect(getActual()).toEqual({
    blockGaps: [12, 12],
    blockTags: ['H2', 'P', 'UL'],
    markdownWhiteSpace: 'normal',
    paragraphWhiteSpace: 'pre-line',
  })
})

const mentionedSession: SessionLinkTarget = {
  id: '44444444-4444-4444-8444-444444444444',
  title: 'Inspect an example workflow',
  task: null,
  repo: 'example/project',
}

function renderPeerMentioningSession({ isMobile }: { isMobile: boolean }) {
  const onSelectPeer = vi.fn<(id: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[linkedLongSession, mentionedSession]}
        isMobile={isMobile}
      >
        <PeerMessage
          message={{
            type: 'peer',
            direction: 'from',
            session_id: linkedLongSession.id,
            content: [{ type: 'text', text: `See ${mentionedSession.id}.` }],
          }}
          onSelectSession={onSelectPeer}
        />
      </MarkdownSessionLinksProvider>,
    )
  })
  const link = container.querySelector('.chat-peer-content a.reference-link')
  if (link === null) throw new Error('Expected a session link in the message')
  return { link, onSelectPeer }
}

it.each([
  { name: 'Enter', key: '{Enter}' },
  { name: 'Space', key: ' ' },
])(
  'does not open the peer when $name is pressed in a sheet from its message',
  async ({ key }) => {
    const { link, onSelectPeer } = renderPeerMentioningSession({
      isMobile: true,
    })
    await act(async () => userEvent.click(link))

    await act(async () => userEvent.keyboard(key))

    const getActual = () => ({
      opened: onSelectPeer.mock.calls,
      sheetOpen: document.querySelector('.reference-sheet') !== null,
    })
    expect(getActual()).toEqual({ opened: [], sheetOpen: true })
  },
)

it('does not open the peer when a hover card from its message is clicked', async () => {
  const { link, onSelectPeer } = renderPeerMentioningSession({
    isMobile: false,
  })
  await act(async () => {
    await userEvent.hover(link)
    await new Promise((resolve) => setTimeout(resolve, 250))
  })
  const card = document.querySelector('.reference-card')
  if (card === null) throw new Error('Expected the hover card')

  await act(async () => userEvent.click(card))

  expect(onSelectPeer.mock.calls).toEqual([])
})
