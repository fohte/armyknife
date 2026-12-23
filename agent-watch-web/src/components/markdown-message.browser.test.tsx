import { err, type Result } from 'neverthrow'
import { act, type ComponentProps, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ConversationMessageRow } from '#components/conversation-message-row'
import { FileContentPreview } from '#components/file-content-preview'
import {
  MarkdownMessage,
  MarkdownSessionLinksProvider,
} from '#components/markdown-message'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import type { WebUiLinkTarget } from '#components/markdown-session-links'
import { PeerMessage } from '#components/peer-message'
import { getImageLightboxState } from '#image-lightbox-state.test'
import type {
  SessionOperation,
  SessionOperationError,
} from '#session-operations'
import { submitSessionOperation } from '#session-operations'
import type { Session, SessionLinkTarget } from '#types'

const { markdownRenderMock, runSessionOperationMock } = vi.hoisted(() => ({
  markdownRenderMock: vi.fn(),
  runSessionOperationMock:
    vi.fn<
      (
        operation: SessionOperation,
      ) => Promise<Result<unknown, SessionOperationError>>
    >(),
}))

vi.mock('react-markdown', async (importOriginal) => {
  const original = await importOriginal<typeof import('react-markdown')>()
  const { createElement } = await import('react')
  const TrackedReactMarkdown = (
    props: ComponentProps<typeof original.default>,
  ) => {
    markdownRenderMock()
    return createElement(original.default, props)
  }
  return { ...original, default: TrackedReactMarkdown }
})

vi.mock('#session-operation-context', async (importOriginal) => {
  const original =
    await importOriginal<typeof import('#session-operation-context')>()
  return {
    ...original,
    useSessionOperations: () => ({
      ...original.useSessionOperations(),
      run: runSessionOperationMock,
    }),
  }
})

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  markdownRenderMock.mockClear()
  runSessionOperationMock.mockReset()
  runSessionOperationMock.mockImplementation(async (operation) => {
    return await submitSessionOperation(operation)
  })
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

const previewTarget: SessionLinkTarget = {
  id: '33333333-3333-4333-8333-333333333333',
  title: 'Inspect the example workflow',
  preview: 'Initial preview text',
  task: null,
  repo: 'example/toolkit',
}
const membershipTarget: SessionLinkTarget = {
  ...previewTarget,
  id: 'AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA',
}
const previewMessage = {
  type: 'assistant' as const,
  text: `Related session: ${previewTarget.id}`,
}
const previewNow = new Date('2030-01-02T03:04:05.000Z')
const onPreviewMessageAction = () => Promise.resolve(true)
const onPreviewMessageActionUnavailable = () => {}

function PreviewUpdateHarness() {
  const [session, setSession] = useState(previewTarget)
  return (
    <>
      <button
        onClick={() => {
          setSession({ ...session, preview: 'Updated preview text' })
        }}
      >
        Update preview
      </button>
      <MarkdownSessionLinksProvider
        onOpenWebUi={() => undefined}
        onSelectMessage={() => undefined}
        onSelectSession={() => undefined}
        sessions={[session]}
      >
        <ConversationMessageRow
          actions={null}
          actionsReady
          isMobile={false}
          message={previewMessage}
          pendingAction={null}
          openInTerminalStatus={null}
          onAction={onPreviewMessageAction}
          onOpenInTerminal={onPreviewMessageActionUnavailable}
          onSelectSession={onPreviewMessageActionUnavailable}
          sessionEngine="claude"
          now={previewNow}
        />
      </MarkdownSessionLinksProvider>
    </>
  )
}

function SessionMembershipUpdateHarness({
  onSelectSession,
}: {
  onSelectSession: (id: string) => void
}) {
  const [sessions, setSessions] = useState<readonly SessionLinkTarget[]>([])
  return (
    <>
      <button
        onClick={() => {
          setSessions([membershipTarget])
        }}
      >
        Add linked session
      </button>
      <MarkdownSessionLinksProvider
        onSelectSession={onSelectSession}
        sessions={sessions}
      >
        <MarkdownMessage>{`Related session: ${membershipTarget.id.toLowerCase()}`}</MarkdownMessage>
      </MarkdownSessionLinksProvider>
    </>
  )
}

function getPreviewUpdateResult(markdownRenderCount: number) {
  return {
    markdownRenderCount,
    sessionCardPreview:
      document.querySelector('.reference-card-meta')?.textContent ?? null,
  }
}

function getSessionMembershipResult(
  initialLinkHref: string | null,
  sessionLink: HTMLAnchorElement,
  onSelectSession: ReturnType<typeof vi.fn<(id: string) => void>>,
) {
  return {
    initialLinkHref,
    href: sessionLink.getAttribute('href'),
    text: sessionLink.textContent,
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  }
}

it('does not reparse existing Markdown when session previews and link callbacks change', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(<PreviewUpdateHarness />)
  })
  markdownRenderMock.mockClear()

  const updateButton = container.querySelector('button')
  const sessionLink = container.querySelector('a.reference-link')
  if (updateButton === null || sessionLink === null) {
    throw new Error('Expected a preview update button and linked session')
  }
  await userEvent.click(updateButton)
  const markdownRenderCount = markdownRenderMock.mock.calls.length

  await act(async () => {
    await userEvent.hover(sessionLink)
    await new Promise((resolve) => setTimeout(resolve, 250))
  })
  expect(getPreviewUpdateResult(markdownRenderCount)).toEqual({
    markdownRenderCount: 0,
    sessionCardPreview: 'Updated preview text',
  })
})

it('links an existing UUID when its session enters the provider', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionMembershipUpdateHarness onSelectSession={onSelectSession} />,
    )
  })

  const initialLinkHref =
    container.querySelector('a.reference-link')?.getAttribute('href') ?? null
  const addSessionButton = container.querySelector('button')
  if (addSessionButton === null) {
    throw new Error('Expected a session membership update button')
  }
  await userEvent.click(addSessionButton)
  const sessionLink =
    container.querySelector<HTMLAnchorElement>('a.reference-link')
  if (sessionLink === null) {
    throw new Error('Expected the known UUID to become a session link')
  }
  await userEvent.click(sessionLink)

  expect(
    getSessionMembershipResult(initialLinkHref, sessionLink, onSelectSession),
  ).toEqual({
    initialLinkHref: null,
    href: `?session=${membershipTarget.id}`,
    text: previewTarget.title,
    selectedIds: [membershipTarget.id],
  })
})

it('toggles nested Markdown details from their summary rows', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage>{`<details>
<summary>A long summary wraps without being shortened</summary>

Outer body.

<details>
<summary>Nested summary</summary>

Nested body.
</details>
</details>`}</MarkdownMessage>,
    )
  })

  const getSummaryRow = () => {
    const row = container.querySelector<HTMLButtonElement>(
      '.markdown-details-summary',
    )
    if (row === null) throw new Error('Expected a details summary row')
    return row
  }
  const getSummaryContent = () => {
    const content = container.querySelector<HTMLElement>(
      '.markdown-details-summary-content',
    )
    if (content === null) throw new Error('Expected details summary content')
    return content
  }

  const snapshot = () => ({
    buttons: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.markdown-details-summary',
      ),
    ).map((button) => ({
      expanded: button.getAttribute('aria-expanded'),
      summary: button.textContent,
    })),
    bodies: Array.from(
      container.querySelectorAll('.markdown-details-body'),
    ).map((body) => body.textContent),
    summaryPadding: [
      getComputedStyle(getSummaryRow()).paddingTop,
      getComputedStyle(getSummaryRow()).paddingBottom,
    ],
    summaryMinHeight: getComputedStyle(getSummaryRow()).minHeight,
    summaryWrap: getComputedStyle(getSummaryContent()).overflowWrap,
  })

  await page.viewport(1280, 800)
  expect(snapshot()).toEqual({
    buttons: [
      {
        expanded: 'false',
        summary: 'A long summary wraps without being shortened',
      },
    ],
    bodies: [],
    summaryPadding: ['2px', '2px'],
    summaryMinHeight: '0px',
    summaryWrap: 'anywhere',
  })

  await page.viewport(390, 844)
  expect(snapshot()).toEqual({
    buttons: [
      {
        expanded: 'false',
        summary: 'A long summary wraps without being shortened',
      },
    ],
    bodies: [],
    summaryPadding: ['11px', '11px'],
    summaryMinHeight: '44px',
    summaryWrap: 'anywhere',
  })

  const outerSummary = container.querySelector<HTMLButtonElement>(
    '.markdown-details-summary',
  )
  if (outerSummary === null) throw new Error('Expected the outer summary row')
  await act(async () => userEvent.click(outerSummary))
  expect(snapshot()).toEqual({
    buttons: [
      {
        expanded: 'true',
        summary: 'A long summary wraps without being shortened',
      },
      { expanded: 'false', summary: 'Nested summary' },
    ],
    bodies: ['Outer body.Nested summary'],
    summaryPadding: ['11px', '11px'],
    summaryMinHeight: '44px',
    summaryWrap: 'anywhere',
  })

  const nestedSummary = container.querySelectorAll<HTMLButtonElement>(
    '.markdown-details-summary',
  )[1]
  if (nestedSummary === undefined)
    throw new Error('Expected the nested summary row')
  await act(async () => userEvent.click(nestedSummary))
  expect(snapshot()).toEqual({
    buttons: [
      {
        expanded: 'true',
        summary: 'A long summary wraps without being shortened',
      },
      { expanded: 'true', summary: 'Nested summary' },
    ],
    bodies: ['Outer body.Nested summaryNested body.', 'Nested body.'],
    summaryPadding: ['11px', '11px'],
    summaryMinHeight: '44px',
    summaryWrap: 'anywhere',
  })
})

it('opens a registered web UI link in its tab instead of navigating the browser', async () => {
  const webUi: WebUiLinkTarget = {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/',
  }
  const onOpenWebUi = vi.fn()
  const currentUrl = window.location.href
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[]}
        webUis={[webUi]}
        onOpenWebUi={onOpenWebUi}
      >
        <MarkdownMessage>
          {
            'Open the [canvas page](http://localhost:43123/studio/page#page-fakehash).'
          }
        </MarkdownMessage>
      </MarkdownSessionLinksProvider>,
    )
  })

  const link = container.querySelector<HTMLAnchorElement>(
    '.markdown-web-ui-link a',
  )
  if (link === null) throw new Error('Expected the registered web UI link')
  await act(async () => userEvent.click(link))
  let modifiedClickAllowed = false
  act(() => {
    modifiedClickAllowed = link.dispatchEvent(
      new MouseEvent('click', {
        bubbles: true,
        cancelable: true,
        metaKey: true,
      }),
    )
  })

  const snapshot = () => ({
    chip: container.querySelector('.markdown-web-ui-link-name')?.textContent,
    linkHref: container.querySelector('a')?.getAttribute('href'),
    target: container.querySelector('a')?.getAttribute('target') ?? null,
    calls: onOpenWebUi.mock.calls,
    modifiedClickAllowed,
    currentUrl: window.location.href,
  })
  expect(snapshot()).toEqual({
    chip: 'Canvas editor',
    linkHref: 'http://localhost:43123/studio/page#page-fakehash',
    target: '_blank',
    calls: [[webUi, 'http://localhost:43123/studio/page#page-fakehash']],
    modifiedClickAllowed: true,
    currentUrl,
  })
})

it('opens relative and same-origin message links through watch-web', async () => {
  const sessionId = 'fixture-session'
  const messageId = 'fixture-message:2'
  const currentUrl = new URL(window.location.href)
  const query = new URLSearchParams({ session: sessionId, message: messageId })
  const relativeHref = `?${query.toString()}`
  const absoluteUrl = new URL(relativeHref, currentUrl)
  const onSelectMessage =
    vi.fn<(sessionId: string, messageId: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[]}
        onSelectMessage={onSelectMessage}
      >
        <MarkdownMessage>
          {`[relative](${relativeHref}) [absolute](${absoluteUrl})`}
        </MarkdownMessage>
      </MarkdownSessionLinksProvider>,
    )
  })
  const links = Array.from(container.querySelectorAll<HTMLAnchorElement>('a'))
  const [relativeLink, absoluteLink] = links
  if (
    links.length !== 2 ||
    relativeLink === undefined ||
    absoluteLink === undefined
  ) {
    throw new Error('Expected both message links')
  }

  await userEvent.click(relativeLink)
  await userEvent.click(absoluteLink)

  const snapshot = () => ({
    links: links.map((link) => ({
      text: link.textContent,
      href: link.getAttribute('href'),
      target: link.getAttribute('target'),
      rel: link.getAttribute('rel'),
    })),
    selectedMessages: onSelectMessage.mock.calls,
    currentUrl: window.location.href,
  })
  expect(snapshot()).toEqual({
    links: [
      {
        text: 'relative',
        href: relativeHref,
        target: '_blank',
        rel: 'noopener noreferrer',
      },
      {
        text: 'absolute',
        href: absoluteUrl.toString(),
        target: '_blank',
        rel: 'noopener noreferrer',
      },
    ],
    selectedMessages: [
      [sessionId, messageId],
      [sessionId, messageId],
    ],
    currentUrl: currentUrl.toString(),
  })
})

it('leaves external message-shaped links to the browser', () => {
  const href =
    'https://example.test/?session=fixture-session&message=fixture-message'
  const onSelectMessage =
    vi.fn<(sessionId: string, messageId: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[]}
        onSelectMessage={onSelectMessage}
      >
        <MarkdownMessage>{`[external message](${href})`}</MarkdownMessage>
      </MarkdownSessionLinksProvider>,
    )
  })
  const link = container.querySelector<HTMLAnchorElement>('a')
  if (link === null) throw new Error('Expected the external message link')
  let defaultAllowed = false
  act(() => {
    defaultAllowed = link.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })

  const snapshot = () => ({
    defaultAllowed,
    href: link.getAttribute('href'),
    target: link.getAttribute('target'),
    selectedMessages: onSelectMessage.mock.calls,
  })
  expect(snapshot()).toEqual({
    defaultAllowed: true,
    href,
    target: '_blank',
    selectedMessages: [],
  })
})

it.each([
  ['Command', { metaKey: true }],
  ['Control', { ctrlKey: true }],
  ['Shift', { shiftKey: true }],
  ['middle', { button: 1 }],
])('leaves %s message-link clicks to the browser', (_name, modifiers) => {
  const onSelectMessage =
    vi.fn<(sessionId: string, messageId: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[]}
        onSelectMessage={onSelectMessage}
      >
        <MarkdownMessage>
          {'[linked message](?session=fixture-session&message=fixture-message)'}
        </MarkdownMessage>
      </MarkdownSessionLinksProvider>,
    )
  })
  const link = container.querySelector<HTMLAnchorElement>('a')
  if (link === null) throw new Error('Expected the message link')
  let defaultAllowed = false
  act(() => {
    defaultAllowed = link.dispatchEvent(
      new MouseEvent('click', {
        bubbles: true,
        cancelable: true,
        ...modifiers,
      }),
    )
  })

  const snapshot = () => ({
    defaultAllowed,
    target: link.getAttribute('target'),
    selectedMessages: onSelectMessage.mock.calls,
  })
  expect(snapshot()).toEqual({
    defaultAllowed: true,
    target: '_blank',
    selectedMessages: [],
  })
})

function getMarkdownLayoutSnapshot() {
  const message = container.firstElementChild
  const paragraph = container.querySelector('p')
  const range = document.createRange()
  if (message === null || paragraph === null) {
    throw new Error('Expected Markdown message blocks to render')
  }
  range.selectNodeContents(paragraph)
  const blocks = Array.from(message.children)
  const blockGaps = blocks.slice(1).map((block, index) => {
    const previous = blocks[index]
    if (previous === undefined) throw new Error('Expected a preceding block')
    return Math.round(
      block.getBoundingClientRect().top -
        previous.getBoundingClientRect().bottom,
    )
  })
  const paragraphLineCount = new Set(
    Array.from(range.getClientRects(), (rect) => Math.round(rect.top)),
  ).size
  const hasHighlightedCode =
    message.querySelector('.syntax-code-block code span[style]') !== null

  return [
    getComputedStyle(message).whiteSpace,
    getComputedStyle(paragraph).whiteSpace,
    paragraphLineCount,
    blocks.map((block) => block.tagName),
    blockGaps,
    hasHighlightedCode,
  ]
}

function getPeerMessageLayoutSnapshot() {
  const peerContent = container.querySelector('.chat-peer-content')
  const table = container.querySelector('.chat-peer-text table')
  if (
    !(peerContent instanceof HTMLElement) ||
    !(table instanceof HTMLElement)
  ) {
    throw new Error('Expected peer message table content to render')
  }

  return {
    contentOverflows: peerContent.scrollWidth > peerContent.clientWidth,
    tableExceedsContent:
      table.getBoundingClientRect().width >
      peerContent.getBoundingClientRect().width,
  }
}

function getTaggedMarkdownSnapshot() {
  const message = container.firstElementChild
  if (!(message instanceof HTMLElement)) {
    throw new Error('Expected a tagged Markdown message to render')
  }
  const blocks = Array.from(message.children)
  const blockGaps = blocks.slice(1).map((block, index) => {
    const previous = blocks[index]
    if (previous === undefined) throw new Error('Expected a preceding block')
    return Math.round(
      block.getBoundingClientRect().top -
        previous.getBoundingClientRect().bottom,
    )
  })

  return {
    blockGaps,
    blockTags: blocks.map((block) => block.tagName),
    heading: message.querySelector('h2')?.textContent ?? null,
    hasOuterTag: message.querySelector('delegation-update') !== null,
    text: message.textContent,
    whiteSpace: getComputedStyle(message).whiteSpace,
  }
}

it('preserves paragraph line breaks without adding blank space between blocks', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage>{`## Retry policy

First line
Second line

- Retry transient failures
- Stop after three attempts

| Attempt | Delay |
| --- | --- |
| 1 | 100 ms |

~~~rust
const maxPreviewItems = 7;
~~~`}</MarkdownMessage>,
    )
  })

  await act(async () => {
    const { highlightCode } = await import('./syntax-highlighter')
    await highlightCode('const maxPreviewItems = 7;', 'rust')
  })

  expect(getMarkdownLayoutSnapshot()).toEqual([
    'normal',
    'pre-line',
    2,
    ['H2', 'P', 'UL', 'TABLE', 'DIV'],
    [12, 12, 12, 12],
    true,
  ])
})

it('renders a single outer tag as a label and formatted Markdown body', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage>{`<delegation-update>
A summary.

- First item
- Second item
</delegation-update>`}</MarkdownMessage>,
    )
  })

  expect(getTaggedMarkdownSnapshot()).toEqual({
    blockGaps: [12, 12],
    blockTags: ['H2', 'P', 'UL'],
    heading: 'delegation-update',
    hasOuterTag: false,
    text: `delegation-update
A summary.

First item
Second item
`,
    whiteSpace: 'normal',
  })
})

it('keeps wide tables inside peer message content', () => {
  container.style.cssText =
    'box-sizing: border-box; display: flex; flex-direction: column; padding: 24px; width: 640px;'
  const target: SessionLinkTarget = {
    id: 'linked-session',
    title: 'Build verification',
    task: null,
    repo: 'example/project',
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider sessions={[target]}>
        <PeerMessage
          message={{
            type: 'peer',
            direction: 'from',
            session_id: target.id,
            content: [
              {
                type: 'text',
                text: `| Check | Result | Details | Owner | Notes |\n| --- | --- | --- | --- | --- |\n| ${'long-entry-'.repeat(12)} | passed | ${'additional-description-'.repeat(12)} | agent | ${'follow-up-'.repeat(12)} |`,
              },
            ],
          }}
          onSelectSession={() => undefined}
        />
      </MarkdownSessionLinksProvider>,
    )
  })

  expect(getPeerMessageLayoutSnapshot()).toEqual({
    contentOverflows: false,
    tableExceedsContent: false,
  })
})

it('shows distinct markers for nested unordered and ordered lists', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage>{`- First item
  - Nested item
    - Third-level item
  1. Nested numbered item
     1. Third-level numbered item

1. First step
   - Nested unordered item
     1. Third-level numbered item`}</MarkdownMessage>,
    )
  })

  const listMarkers = Array.from(
    container.querySelectorAll('ul, ol'),
    (list) => [list.tagName, getComputedStyle(list).listStyleType],
  )

  expect(listMarkers).toEqual([
    ['UL', 'disc'],
    ['UL', 'circle'],
    ['UL', 'square'],
    ['OL', 'lower-alpha'],
    ['OL', 'lower-roman'],
    ['OL', 'decimal'],
    ['UL', 'circle'],
    ['OL', 'lower-roman'],
  ])
})

it('links known session IDs in messages and code while leaving unknown IDs plain', async () => {
  const linkedId = '11111111-1111-4111-8111-111111111111'
  const unknownId = '22222222-2222-4222-8222-222222222222'
  const fencedCode = `let sessionId = "${linkedId}";
let unknownId = "${unknownId}";
`
  const linkedSession: Session = {
    id: linkedId,
    category: 'in_progress',
    isPaused: false,
    kind: 'Plan',
    title: 'Inspect the retry path',
    preview: null,
    elapsedSeconds: 30,
    unread: false,
    task: null,
    repo: 'example/toolkit',
    project: 'example toolkit',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
  const onSelectSession = vi.fn<(id: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        onSelectSession={onSelectSession}
        sessions={[linkedSession]}
      >
        <MarkdownMessage>{`The session ${linkedId} is active, while ${unknownId} is unknown.

Use \`${linkedId}\` to open it.

~~~rust
${fencedCode}~~~`}</MarkdownMessage>
      </MarkdownSessionLinksProvider>,
    )
  })

  await act(async () => {
    const { highlightCode } = await import('./syntax-highlighter')
    await highlightCode(fencedCode, 'rust')
  })

  const paragraphLink = container.querySelector('p a')
  const codeLink = container.querySelector('.syntax-code-block a')
  if (paragraphLink === null || codeLink === null) {
    throw new Error(
      'Expected session links to render in prose and highlighted code',
    )
  }
  await userEvent.click(paragraphLink)
  await userEvent.click(codeLink)

  const getActual = () => ({
    text: container.textContent,
    highlightedCode:
      container.querySelector('.syntax-code-block code span[style]') !== null,
    links: Array.from(container.querySelectorAll('a'), (link) => ({
      text: link.textContent,
      title: link.title,
      underlineStyle: getComputedStyle(link).textDecorationStyle,
      state: link.querySelector('svg')?.getAttribute('aria-label') ?? null,
      href: link.getAttribute('href'),
      insideCode: link.closest('code') !== null,
      insidePre: link.closest('pre') !== null,
    })),
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  })
  const expected = {
    text: `The session Inspect the retry path is active, while ${unknownId} is unknown.\nUse ${linkedId} to open it.\nrustCopylet sessionId = "${linkedId}";\nlet unknownId = "${unknownId}";\n`,
    highlightedCode: true,
    links: [
      {
        text: 'Inspect the retry path',
        title: '',
        underlineStyle: 'dotted',
        state: 'Working',
        href: `?session=${linkedId}`,
        insideCode: false,
        insidePre: false,
      },
      {
        text: linkedId,
        title: '',
        underlineStyle: 'dotted',
        state: null,
        href: `?session=${linkedId}`,
        insideCode: true,
        insidePre: false,
      },
      {
        text: linkedId,
        title: '',
        underlineStyle: 'dotted',
        state: null,
        href: `?session=${linkedId}`,
        insideCode: true,
        insidePre: true,
      },
    ],
    selectedIds: [linkedId, linkedId],
  }
  expect(getActual()).toEqual(expected)
})

it.each([
  ['a message', false, previewTarget.title],
  ['a document under review', true, previewTarget.id],
])('labels a session link in %s', (_, asWritten, text) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider sessions={[previewTarget]}>
        <ReferencesAsWritten value={asWritten}>
          <MarkdownMessage>{previewMessage.text}</MarkdownMessage>
        </ReferencesAsWritten>
      </MarkdownSessionLinksProvider>,
    )
  })

  expect(container.querySelector('a.reference-link')?.textContent).toBe(text)
})

it('keeps a session ID as written in an attached markdown file', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider sessions={[previewTarget]}>
        <FileContentPreview
          file={{
            name: 'notes.md',
            source: '/api/files/fixture-notes',
            size: 64,
            isImage: false,
            previewType: 'markdown',
            available: true,
          }}
          textContent={previewMessage.text}
        />
      </MarkdownSessionLinksProvider>,
    )
  })

  expect(container.querySelector('a.reference-link')?.textContent).toBe(
    previewTarget.id,
  )
})

it('opens a sheet when a phone reader taps a session in a message', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        isMobile
        onSelectSession={onSelectSession}
        sessions={[previewTarget]}
      >
        <MarkdownMessage>{previewMessage.text}</MarkdownMessage>
      </MarkdownSessionLinksProvider>,
    )
  })

  const link = container.querySelector('a.reference-link')
  if (link === null) throw new Error('Expected a session link')
  await act(async () => userEvent.click(link))

  const getActual = () => ({
    sheet:
      document.querySelector('[role="dialog"]')?.getAttribute('aria-label') ??
      null,
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual({ sheet: 'Reference', selectedIds: [] })
})

it('confirms the cwd before execution and shows the returned status', async () => {
  const requests: { url: string; body: unknown }[] = []
  const onCommandExecuted = vi.fn()
  const execution: { resolve?: (response: Response) => void } = {}
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url =
        typeof input === 'string'
          ? input
          : input instanceof URL
            ? input.href
            : input.url
      const bodyText = init?.body
      const body = JSON.parse(
        typeof bodyText === 'string' ? bodyText : '{}',
      ) as unknown
      requests.push({ url, body })
      if (url.endsWith('/commands/execute')) {
        return Promise.resolve(Response.json({ runId: 'run-1' }))
      }
      if (url.includes('/commands/runs/')) {
        return new Promise<Response>((resolve) => {
          execution.resolve = resolve
        })
      }
      return Promise.resolve(
        new Response(JSON.stringify({ cwd: '/workspace/example' }), {
          headers: { 'Content-Type': 'application/json' },
        }),
      )
    }),
  )
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage
        onCommandExecuted={onCommandExecuted}
        sessionId="sample-session"
      >
        {'Run `! printf safe`.'}
      </MarkdownMessage>,
    )
  })

  const runButton = container.querySelector('button')
  if (!(runButton instanceof HTMLButtonElement)) {
    throw new Error('Expected a command button')
  }
  await act(async () => userEvent.click(runButton))
  const dialog = document.body.querySelector('[role="dialog"]')
  if (!(dialog instanceof HTMLElement)) {
    throw new Error('Expected a confirmation dialog')
  }
  const confirmButton = Array.from(dialog.querySelectorAll('button')).find(
    (button) => button.textContent === 'Run command',
  )
  if (!(confirmButton instanceof HTMLButtonElement)) {
    throw new Error('Expected the confirmation button')
  }
  const confirmation = {
    cwd: Array.from(
      dialog.querySelectorAll('dd code'),
      (node) => node.textContent,
    ),
    commands: Array.from(
      dialog.querySelectorAll('dd pre'),
      (node) => node.textContent,
    ),
  }
  await act(async () => userEvent.click(confirmButton))
  const disabledWhileRunning = runButton.disabled
  await vi.waitFor(() => {
    expect(execution.resolve).toBeDefined()
  })
  const completeExecution = execution.resolve
  if (completeExecution === undefined) {
    throw new Error('Expected the execution request to start')
  }
  await act(async () => {
    completeExecution(
      Response.json({
        status: 'finished',
        exitCode: 0,
        succeeded: true,
        timedOut: false,
      }),
    )
    await vi.waitFor(() => {
      expect(onCommandExecuted).toHaveBeenCalled()
    })
  })

  const getSnapshot = () => ({
    confirmation,
    dialog: document.body.querySelector('[role="dialog"]')?.textContent ?? null,
    status: container.querySelector('[role="status"]')?.textContent ?? null,
    disabledWhileRunning,
    refreshCalls: onCommandExecuted.mock.calls.length,
    requests,
    operations: runSessionOperationMock.mock.calls.map(
      ([operation]) => operation,
    ),
  })
  expect(getSnapshot()).toEqual({
    confirmation: {
      cwd: ['/workspace/example'],
      commands: ['printf safe'],
    },
    dialog: null,
    status: 'Completed',
    disabledWhileRunning: true,
    refreshCalls: 1,
    requests: [
      {
        url: '/api/sessions/sample-session/commands/preview',
        body: {
          messageText: 'Run `! printf safe`.',
          commands: ['printf safe'],
        },
      },
      {
        url: '/api/sessions/sample-session/commands/execute',
        body: {
          messageText: 'Run `! printf safe`.',
          commands: ['printf safe'],
        },
      },
      { url: '/api/sessions/sample-session/commands/runs/run-1', body: {} },
    ],
    operations: [
      {
        type: 'command_preview',
        sessionId: 'sample-session',
        messageText: 'Run `! printf safe`.',
        commands: ['printf safe'],
      },
      {
        type: 'command_execute',
        sessionId: 'sample-session',
        messageText: 'Run `! printf safe`.',
        commands: ['printf safe'],
      },
    ],
  })
})

it('opens a Markdown image in the modal lightbox', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage>
        {'![Fixture illustration](/fixture-illustration.png)'}
      </MarkdownMessage>,
    )
  })

  const enlarge = container.querySelector<HTMLButtonElement>(
    'button[aria-label="Enlarge Fixture illustration"]',
  )
  if (enlarge === null) throw new Error('Expected the Markdown image button')
  await act(async () => userEvent.click(enlarge))

  expect(getImageLightboxState()).toEqual({
    open: true,
    isModal: true,
    imageAlt: 'Fixture illustration',
  })
})

it('renders a copied assistant image from its stored URL', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage
        imageSources={{
          '/tmp/fixture.png':
            '/api/sessions/fixture-session/answer-images/fixture-key',
        }}
      >
        {'![](/tmp/fixture.png)'}
      </MarkdownMessage>,
    )
  })

  const getActual = () => ({
    imageSource:
      container
        .querySelector<HTMLImageElement>('.chat-user-image')
        ?.getAttribute('src') ?? null,
    unavailableMessage:
      container.querySelector('.markdown-image-unavailable')?.textContent ??
      null,
  })
  expect(getActual()).toEqual({
    imageSource: '/api/sessions/fixture-session/answer-images/fixture-key',
    unavailableMessage: null,
  })
})

it('renders copied images with spaces and non-ASCII path characters', () => {
  const path = '/tmp/画像 samples/final image.png'
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage
        imageSources={{
          [path]: '/api/sessions/fixture-session/answer-images/fixture-key',
        }}
      >
        {`![](<${path}>)`}
      </MarkdownMessage>,
    )
  })

  const getActual = () => ({
    imageSource:
      container
        .querySelector<HTMLImageElement>('.chat-user-image')
        ?.getAttribute('src') ?? null,
    unavailableMessage:
      container.querySelector('.markdown-image-unavailable')?.textContent ??
      null,
  })
  expect(getActual()).toEqual({
    imageSource: '/api/sessions/fixture-session/answer-images/fixture-key',
    unavailableMessage: null,
  })
})

it('shows an unavailable message for an unmapped reference image', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage imageSources={{}} unmappedImagePathsAreLocal>
        {'![fixture][sample-image]\n\n[sample-image]: </tmp/fixture.png>'}
      </MarkdownMessage>,
    )
  })

  const getActual = () => ({
    imageSource:
      container
        .querySelector<HTMLImageElement>('.chat-user-image')
        ?.getAttribute('src') ?? null,
    unavailableMessage:
      container.querySelector('.markdown-image-unavailable')?.textContent ??
      null,
  })
  expect(getActual()).toEqual({
    imageSource: null,
    unavailableMessage: '表示できません: /tmp/fixture.png',
  })
})

it('keeps the link next to an expandable linked Markdown image', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage>
        {
          '[![Fixture illustration](/fixture-illustration.png)](https://example.test/article)'
        }
      </MarkdownMessage>,
    )
  })

  const enlarge = container.querySelector<HTMLButtonElement>(
    'button[aria-label="Enlarge Fixture illustration"]',
  )
  if (enlarge === null) throw new Error('Expected the linked image button')
  await act(async () => userEvent.click(enlarge))

  const getActual = () => ({
    lightbox: getImageLightboxState(),
    linkHref:
      container
        .querySelector<HTMLAnchorElement>('.markdown-image-link')
        ?.getAttribute('href') ?? null,
    imageHasNoLinkAncestor: enlarge.closest('a') === null,
  })
  expect(getActual()).toEqual({
    lightbox: {
      open: true,
      isModal: true,
      imageAlt: 'Fixture illustration',
    },
    linkHref: 'https://example.test/article',
    imageHasNoLinkAncestor: true,
  })
})

it('keeps a separate open action for a linked Markdown image targeting a web UI', async () => {
  const webUi: WebUiLinkTarget = {
    name: 'Canvas editor',
    url: 'https://canvas.example.invalid/studio/',
  }
  const targetUrl =
    'https://canvas.example.invalid/studio/pages/sample#page-fixture'
  const onOpenWebUi = vi.fn()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[]}
        webUis={[webUi]}
        onOpenWebUi={onOpenWebUi}
      >
        <MarkdownMessage>
          {`[![Fixture illustration](/fixture-illustration.png)](${targetUrl})`}
        </MarkdownMessage>
      </MarkdownSessionLinksProvider>,
    )
  })

  const openLink = container.querySelector<HTMLAnchorElement>(
    '.markdown-image-link',
  )
  const enlarge = container.querySelector<HTMLButtonElement>(
    'button[aria-label="Enlarge Fixture illustration"]',
  )
  if (openLink === null) {
    throw new Error('Expected a separate link for the registered web UI')
  }
  const registeredLink = openLink
  if (enlarge === null) throw new Error('Expected the linked image button')
  let nativeLinkDefaultPrevented = false
  const recordLinkDefault = (event: MouseEvent) => {
    if (
      event.target instanceof Element &&
      event.target.closest('.markdown-image-link') !== null
    ) {
      nativeLinkDefaultPrevented = event.defaultPrevented
    }
  }
  container.addEventListener('click', recordLinkDefault)
  await act(async () => userEvent.click(registeredLink))
  container.removeEventListener('click', recordLinkDefault)
  await act(async () => userEvent.click(enlarge))

  function getState() {
    return {
      link: {
        href: registeredLink.getAttribute('href'),
        label: registeredLink.getAttribute('aria-label'),
        rel: registeredLink.getAttribute('rel'),
        target: registeredLink.getAttribute('target'),
        text: registeredLink.textContent,
      },
      lightbox: getImageLightboxState(),
      onOpenWebUi: onOpenWebUi.mock.calls,
      nativeLinkDefaultPrevented,
      webUiName: container.querySelector('.markdown-web-ui-link-name')
        ?.textContent,
    }
  }
  expect(getState()).toEqual({
    link: {
      href: targetUrl,
      label: null,
      rel: 'noopener noreferrer',
      target: '_blank',
      text: 'Open link',
    },
    lightbox: {
      open: true,
      isModal: true,
      imageAlt: 'Fixture illustration',
    },
    onOpenWebUi: [[webUi, targetUrl]],
    nativeLinkDefaultPrevented: true,
    webUiName: 'Canvas editor',
  })
})

it('shows a preview error and allows the command to be retried', async () => {
  runSessionOperationMock.mockImplementationOnce(() =>
    Promise.resolve(err(new Error('Preview failed'))),
  )
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(Response.json({ cwd: '/workspace/example' }))),
  )
  root = createRoot(container)
  act(() => {
    root?.render(
      <MarkdownMessage sessionId="sample-session">
        {'Run `! printf safe`.'}
      </MarkdownMessage>,
    )
  })

  const runButton = container.querySelector('button')
  if (!(runButton instanceof HTMLButtonElement)) {
    throw new Error('Expected a command button')
  }
  await act(async () => userEvent.click(runButton))
  const failure = {
    dialog: document.body.querySelector('[role="dialog"]')?.textContent ?? null,
    status: container.querySelector('[role="status"]')?.textContent ?? null,
    buttonLabel: runButton.textContent,
    buttonDisabled: runButton.disabled,
  }

  await act(async () => userEvent.click(runButton))
  const retry = {
    dialog: document.body.querySelector('[role="dialog"]')?.textContent ?? null,
    buttonLabel: runButton.textContent,
    runOperations: runSessionOperationMock.mock.calls.map(
      ([operation]) => operation,
    ),
  }

  const getSnapshot = () => ({ failure, retry })
  expect(getSnapshot()).toEqual({
    failure: {
      dialog: null,
      status: 'Preview failed',
      buttonLabel: 'Failed',
      buttonDisabled: false,
    },
    retry: {
      dialog:
        'Run agent command?Review the command and working directory before it runs.Working directory/workspace/exampleCommandprintf safeCancelRun command',
      buttonLabel: 'Run command 1',
      runOperations: [
        {
          type: 'command_preview',
          sessionId: 'sample-session',
          messageText: 'Run `! printf safe`.',
          commands: ['printf safe'],
        },
        {
          type: 'command_preview',
          sessionId: 'sample-session',
          messageText: 'Run `! printf safe`.',
          commands: ['printf safe'],
        },
      ],
    },
  })
})
