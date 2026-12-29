import '#index.css'
import '#components/mobile-conversation-layout.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ReferenceWriter } from '#components/markdown-reference-links'
import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { formatMessageTime } from '#components/message-time'
import { UserWithContent } from '#components/user-with-content'
import { getImageLightboxState } from '#image-lightbox-state.test'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import type { ChatItem, RewindMode } from '#types'

const imageSource = 'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs='
const largeImageSource =
  'data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%221200%22 height=%22900%22%3E%3Crect width=%221200%22 height=%22900%22 fill=%22%23dbeafe%22/%3E%3C/svg%3E'
const now = new Date(2026, 5, 2, 0, 3)

let container: HTMLDivElement
let root: Root | null = null

function render(
  message: Extract<
    ChatItem,
    { type: 'user' | 'queued_user' | 'user_with_content' }
  >,
  props: Partial<ComponentProps<typeof UserWithContent>> = {},
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(<UserWithContent message={message} now={now} {...props} />)
  })
}

function snapshot() {
  const group = container.querySelector('.chat-user-group')
  return group === null
    ? null
    : Array.from(group.children)
        .flatMap((child) => {
          if (child.tagName === 'DIALOG') return []
          if (child.classList.contains('message-actions')) {
            return Array.from(child.children).filter(
              (actionChild) =>
                !actionChild.classList.contains('message-actions-toolbar'),
            )
          }
          return [child]
        })
        .flatMap((child) =>
          child.classList.contains('chat-user-frame')
            ? Array.from(child.children)
            : [child],
        )
        .map(
          (child) =>
            child.querySelector(':scope > * > * > .chat-user-message') ?? child,
        )
        .map((child) => {
          const image = child.querySelector('img')
          return {
            className: image?.className ?? child.className,
            text: child.textContent,
            source:
              child instanceof HTMLImageElement
                ? child.getAttribute('src')
                : (image?.getAttribute('src') ?? null),
          }
        })
}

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

it('renders the sender, text, and image in message order', () => {
  render({
    type: 'user_with_content',
    from: 'Example session',
    content: [
      { type: 'text', text: 'Before the image ' },
      { type: 'image', source: imageSource, available: true },
      { type: 'text', text: ' after it.' },
    ],
  })

  expect(snapshot()).toEqual([
    { className: 'chat-from', text: 'From Example session', source: null },
    {
      className: 'markdown-message chat-user-message',
      text: 'Before the image',
      source: null,
    },
    { className: 'chat-user-image', text: '', source: imageSource },
    {
      className: 'markdown-message chat-user-message',
      text: 'after it.',
      source: null,
    },
  ])
})

it('bounds a large attached image in a 1000px conversation pane', async () => {
  container.style.width = '1000px'
  container.style.display = 'flex'
  container.style.flexDirection = 'column'
  render({
    type: 'user_with_content',
    content: [
      { type: 'text', text: 'Inspect this screenshot.' },
      { type: 'image', source: largeImageSource, available: true },
    ],
  })

  const image = container.querySelector<HTMLImageElement>('.chat-user-image')
  await image?.decode()

  const size =
    image === null
      ? null
      : (() => {
          const { width, height } = image.getBoundingClientRect()
          return { width, height }
        })()
  expect(size).toEqual({ width: 560, height: 420 })
})

function frameLayout() {
  const frame = container.querySelector('.chat-user-frame')
  if (frame === null) return null
  const style = getComputedStyle(frame)
  const bounds = frame.getBoundingClientRect()
  // The top and bottom of what each part draws, without its own padding.
  const contents = Array.from(frame.children, (part) => {
    const text = part.querySelector('.chat-user-message') ?? part
    // A folded text is cut by its clip, and the message reaches further.
    const box = (
      part.querySelector('.folded-user-text-clip') ?? part
    ).getBoundingClientRect()
    const { paddingTop, paddingBottom } = getComputedStyle(text)
    return {
      top: box.top + Number.parseFloat(paddingTop),
      bottom: box.bottom - Number.parseFloat(paddingBottom),
    }
  })
  return {
    // From the top of the frame to its bottom, around and between the parts.
    spaces: [...contents, { top: bounds.bottom, bottom: bounds.bottom }].map(
      ({ top }, index) =>
        Math.round(top - (contents[index - 1]?.bottom ?? bounds.top)),
    ),
    border: `${style.borderTopWidth} ${style.borderTopStyle} ${style.borderTopColor}`,
    padding: style.padding,
    gap: style.rowGap,
    rightGap: Math.round(
      container.getBoundingClientRect().right - bounds.right,
    ),
    parts: Array.from(frame.children, (part) => {
      const text = part.querySelector('.chat-user-message') ?? part
      return {
        leftInset: Math.round(text.getBoundingClientRect().left - bounds.left),
        border: getComputedStyle(part).borderTopWidth,
        background: getComputedStyle(part).backgroundColor,
      }
    }),
  }
}

function outlined(padding: string, partCount: number, spaceBelow = 11) {
  return {
    // The outline is 1px, the padding and the gap between parts 10px.
    spaces: [11, ...Array<number>(partCount - 1).fill(10), spaceBelow],
    border: '1px dashed rgb(113, 113, 122)',
    padding,
    gap: '10px',
    rightGap: 0,
    parts: Array.from({ length: partCount }, () => ({
      leftInset: 15,
      border: '0px',
      background: 'rgba(0, 0, 0, 0)',
    })),
  }
}

const textPart = { type: 'text', text: 'Inspect these samples.' } as const
const imagePart = {
  type: 'image',
  source: imageSource,
  available: true,
} as const
const largeImagePart = { ...imagePart, source: largeImageSource }
const tallImagePart = {
  ...imagePart,
  source:
    'data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%22900%22 height=%221200%22/%3E',
}
const unavailableImagePart = { ...imagePart, available: false }
const filePart = { type: 'file', name: 'sample.html' } as const
const longTextPart = {
  type: 'text',
  text: Array.from(
    { length: 20 },
    (_, index) => `Fixture line ${String(index + 1)}`,
  ).join('\n'),
} as const

it.each([
  {
    name: 'outlines the whole of a queued message that ends with a file on a desktop',
    type: 'queued_user' as const,
    content: [textPart, imagePart, filePart],
    undelivered: false,
    isMobile: false,
    expected: outlined('10px 14px', 3),
  },
  {
    name: 'outlines the whole of a queued message that ends with a file on a phone',
    type: 'queued_user' as const,
    content: [textPart, imagePart, filePart],
    undelivered: false,
    isMobile: true,
    expected: outlined('10px 14px', 3),
  },
  {
    name: 'outlines the whole of a queued message that ends with an image',
    type: 'queued_user' as const,
    content: [textPart, imagePart],
    undelivered: false,
    isMobile: false,
    expected: outlined('10px 14px 14px', 2, 15),
  },
  {
    name: 'outlines the whole of a queued message that ends with an unavailable image',
    type: 'queued_user' as const,
    content: [textPart, unavailableImagePart],
    undelivered: false,
    isMobile: false,
    expected: outlined('10px 14px', 2),
  },
  {
    name: 'outlines the whole of a queued message that ends with a short text',
    type: 'queued_user' as const,
    content: [textPart],
    undelivered: false,
    isMobile: false,
    expected: outlined('10px 14px', 1),
  },
  {
    name: 'outlines the whole of a queued message that ends with a folded text',
    type: 'queued_user' as const,
    content: [longTextPart],
    undelivered: false,
    isMobile: false,
    // Below the text: 10px, the 32px fold button, and the outline.
    expected: outlined('10px 14px 0px', 1, 43),
  },
  {
    name: 'draws no outline around a read message',
    type: 'user_with_content' as const,
    content: [textPart, imagePart, filePart],
    undelivered: false,
    isMobile: false,
    expected: null,
  },
  {
    name: 'draws no outline around an undelivered message',
    type: 'queued_user' as const,
    content: [textPart, imagePart, filePart],
    undelivered: true,
    isMobile: false,
    expected: null,
  },
])('$name', ({ type, content, undelivered, isMobile, expected }) => {
  container.style.cssText =
    'display: flex; flex-direction: column; width: 600px'
  container.className = 'conversation-scroll'
  render(
    { type, content, ...(undelivered ? { undelivered: true } : {}) },
    { isMobile },
  )

  expect(frameLayout()).toEqual(expected)
})

async function renderQueuedLargeImage(
  width: number,
  props: Partial<ComponentProps<typeof UserWithContent>> = {},
  before: readonly (typeof longTextPart)[] = [],
  image = largeImagePart,
) {
  container.style.cssText = `display: flex; flex-direction: column; width: ${String(width)}px`
  container.className = 'conversation-scroll'
  render({ type: 'queued_user', content: [...before, image] }, props)
  await container.querySelector<HTMLImageElement>('.chat-user-image')?.decode()
}

function widthOf(selector: string) {
  return Math.round(
    container.querySelector(selector)?.getBoundingClientRect().width ?? 0,
  )
}

it.each([
  {
    name: 'a large image on a desktop',
    width: 1000,
    isMobile: false,
    image: largeImagePart,
    expected: { frame: 590, image: { width: 560, height: 420 } },
  },
  {
    name: 'a large image on a phone',
    width: 390,
    isMobile: true,
    image: largeImagePart,
    expected: { frame: 359, image: { width: 329, height: 247 } },
  },
  {
    name: 'a tall image limited by its height',
    width: 1000,
    isMobile: false,
    image: tallImagePart,
    expected: { frame: 390, image: { width: 360, height: 480 } },
  },
])(
  'fits the outline to $name',
  async ({ width, isMobile, image, expected }) => {
    await renderQueuedLargeImage(width, { isMobile }, [], image)

    const sizes = () => {
      const bounds = container
        .querySelector('.chat-user-image')
        ?.getBoundingClientRect()
      return {
        frame: widthOf('.chat-user-frame'),
        image: {
          width: Math.round(bounds?.width ?? 0),
          height: Math.round(bounds?.height ?? 0),
        },
      }
    }
    expect(sizes()).toEqual(expected)
  },
)

it('puts Show all right under its text at the full width of the outline', async () => {
  await renderQueuedLargeImage(1000, {}, [longTextPart])

  const layout = () => {
    const top = container
      .querySelector('.folded-user-text-toggle')
      ?.getBoundingClientRect().top
    const textBottom = container
      .querySelector('.folded-user-text-clip')
      ?.getBoundingClientRect().bottom
    return {
      frame: widthOf('.chat-user-frame'),
      toggle: widthOf('.folded-user-text-toggle'),
      gapBelowText: Math.round((top ?? 0) - (textBottom ?? 0)),
    }
  }
  expect(layout()).toEqual({ frame: 590, toggle: 588, gapBelowText: 10 })
})

const sentAt = '2026-06-01T12:00:00Z'

it.each([
  { name: 'queued', undelivered: false, label: 'You · Queued' },
  {
    name: 'undelivered',
    undelivered: true,
    label: `You · ${formatMessageTime(sentAt, now) ?? 'invalid timestamp'}`,
  },
])('labels a $name prompt', ({ undelivered, label }) => {
  render({
    type: 'queued_user',
    content: [{ type: 'text', text: 'Please rerun the example check.' }],
    timestamp: sentAt,
    ...(undelivered ? { undelivered: true } : {}),
  })

  expect(snapshot()).toEqual([
    {
      className: 'chat-from',
      text: label,
      source: null,
    },
    {
      className: 'markdown-message chat-user-message',
      text: 'Please rerun the example check.',
      source: null,
    },
  ])
})

it('labels undelivered controls and announces only their error', () => {
  render(
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the example check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    {
      undelivered: {
        state: 'resumeResend',
        count: 2,
        messageIds: ['fixture-first-id', 'fixture-second-id'],
        error: 'One message could not be resent.',
        onResend: () => undefined,
        onDiscard: () => undefined,
      },
    },
  )

  expect(undeliveredAccessibilitySnapshot()).toEqual({
    articleLabel: 'Your message, not delivered',
    bandRole: null,
    errorRole: 'alert',
    actionLabels: ['Resume and resend 2 messages', 'Discard 2 messages'],
  })
})

function undeliveredAccessibilitySnapshot() {
  const group = container.querySelector('.chat-user-group')
  const band = container.querySelector('.chat-undelivered-band')
  const error = container.querySelector('.chat-undelivered-error')
  return {
    articleLabel: group?.getAttribute('aria-label'),
    bandRole: band?.getAttribute('role') ?? null,
    errorRole: error?.getAttribute('role'),
    actionLabels: Array.from(
      container.querySelectorAll('.chat-undelivered-actions button'),
    ).map((button) => button.getAttribute('aria-label')),
  }
}

it('marks server command results for the output navigation target', () => {
  render({
    type: 'user',
    text: `Command exited with code 1 in /workspace/example.

Command:
\`\`\`text
$ printf 'sample output'
\`\`\`

Output:
\`\`\`text
(empty)
\`\`\``,
  })

  expect(
    container
      .querySelector<HTMLElement>('.chat-user-group')
      ?.getAttribute('data-command-result') ?? null,
  ).toEqual('true')
})

it('marks the command result as highlighted after Show output is selected', () => {
  render(
    {
      type: 'user',
      text: `Command exited with code 1 in /workspace/example.

Command:
\`\`\`text
$ printf sample
\`\`\`

Output:
\`\`\`text
(empty)
\`\`\``,
    },
    { commandOutputHighlighted: true },
  )

  const actual = () => ({
    isCommandResult:
      container
        .querySelector('.chat-user-group')
        ?.getAttribute('data-command-result') ?? null,
    isHighlighted:
      container
        .querySelector('.chat-user-group')
        ?.getAttribute('data-command-output-highlighted') ?? null,
  })
  expect(actual()).toEqual({ isCommandResult: 'true', isHighlighted: 'true' })
})

const scriptResult = `Command exited with code 0 in ~/src/example.

Command:
\`\`\`
$ cd packages/example
make
\`\`\`

Output:
\`\`\`
built
\`\`\``

function commandResultSnapshot() {
  const group = container.querySelector('.chat-user-group')
  return {
    ownMessage: group?.getAttribute('data-own-message') ?? null,
    label: group?.getAttribute('aria-label') ?? null,
    hasSender: container.querySelector('.chat-from') !== null,
    heading: container.querySelector('.command-result-heading')?.textContent,
    lines:
      container.querySelector('.command-result-lines')?.textContent ?? null,
    output: container.querySelector('.command-result-output')?.textContent,
  }
}

it('shows a command result as a frame whose lines open and close', async () => {
  const timestamp = '2026-06-01T12:00:00Z'
  const localTime = formatMessageTime(timestamp, now) ?? 'invalid timestamp'
  render(
    { type: 'user', text: scriptResult, timestamp, rewindId: 'fixture' },
    { canRewind: true },
  )
  const toggle = async () => {
    const button = container.querySelector('button[aria-expanded]')
    if (button !== null) await act(async () => userEvent.click(button))
    return commandResultSnapshot()
  }
  const closed = {
    ownMessage: null,
    label: null,
    hasSender: false,
    heading: `Rancd packages/example+1 line${localTime}`,
    lines: null,
    output: '~/src/example\nbuilt',
  }

  const toggledStates = async () => [
    commandResultSnapshot(),
    await toggle(),
    await toggle(),
  ]
  const opened = {
    ...closed,
    heading: `Rancd packages/exampleHide lines${localTime}`,
    lines: 'cd packages/example\nmake',
  }

  expect(await toggledStates()).toEqual([closed, opened, closed])
})

function renderTodoResult({
  isMobile = false,
  onSelectCard = () => {},
}: {
  isMobile?: boolean
  onSelectCard?: () => void
} = {}) {
  const stores = createReferencedItemStores()
  const card = {
    status: 'found' as const,
    value: {
      reference: 'todo-3',
      title: 'Run the checks',
      state: 'done' as const,
    },
  }
  const request = vi.fn()
  const items = {
    ...stores,
    cards: { ...stores.cards, get: () => card, request },
  }
  const text = scriptResult.replace(
    '\n\n',
    '\n\nRun from todo-3, which is now done.\n\n',
  )
  root = createRoot(container)
  act(() => {
    root?.render(
      <ReferencedItemsContext.Provider value={items}>
        <MarkdownSessionLinksProvider sessions={[]} onSelectCard={onSelectCard}>
          <ReferenceWriter.Provider value="sample-session">
            <UserWithContent
              message={{ type: 'user', text }}
              now={now}
              isMobile={isMobile}
            />
          </ReferenceWriter.Provider>
        </MarkdownSessionLinksProvider>
      </ReferencedItemsContext.Provider>,
    )
  })
  return { request }
}

it('links the to-do of a command result and looks it up', () => {
  const { request } = renderTodoResult()

  const actual = () => {
    const line = container.querySelector('.command-result-todo')
    return {
      text: line?.textContent,
      href: line?.querySelector('a')?.getAttribute('href'),
      requested: request.mock.calls,
    }
  }
  expect(actual()).toEqual({
    text: 'todo-3Run the checks · now done',
    href: '?session=sample-session&message=todo-3',
    requested: [[['sample-session/todo-3']]],
  })
})

it('shows the to-do of a command result in a sheet on a tap on a phone', async () => {
  const onSelectCard = vi.fn()
  renderTodoResult({ isMobile: true, onSelectCard })
  const link = container.querySelector('.command-result-todo a')

  if (link !== null) await act(async () => userEvent.click(link))

  const actual = () => {
    const sheet = document.querySelector('[role="dialog"]')
    return {
      sheet: sheet?.getAttribute('aria-label'),
      title: sheet?.querySelector('.reference-card-title')?.textContent,
      href: sheet
        ?.querySelector('.reference-card-action > a')
        ?.getAttribute('href'),
      selected: onSelectCard.mock.calls,
    }
  }
  expect(actual()).toEqual({
    sheet: 'Reference',
    title: 'Run the checks',
    href: '?session=sample-session&message=todo-3',
    selected: [],
  })
})

it.each([
  { status: 'exited with code 1', expected: 'Exit 1' },
  { status: 'cancelled', expected: 'Cancelled' },
  { status: 'timed out after 30 minutes', expected: 'Timed out' },
])(
  'heads the frame of a command that $status with $expected',
  ({ status, expected }) => {
    render({
      type: 'user',
      text: scriptResult.replace('exited with code 0', status),
    })

    expect(
      container.querySelector('.command-result-status')?.textContent,
    ).toEqual(expected)
  },
)

it('opens the message actions when the output is tapped on a phone', async () => {
  const onMobileMessageTap = vi.fn()
  render(
    { type: 'user', text: scriptResult },
    { isMobile: true, messageActionsIndex: 0, onMobileMessageTap },
  )

  const output = container.querySelector('.command-result-output')
  if (output === null) throw new Error('Expected the output of the result')
  await act(async () => userEvent.click(output))

  expect(onMobileMessageTap.mock.calls).toEqual([[0]])
})

it.each([
  {
    name: 'a phone',
    pane: { className: 'conversation-pane', mobile: true },
    expected: { maxWidth: '100%', marginTop: '0px', paddingTop: '0px' },
  },
  {
    name: 'a desktop',
    pane: { className: 'conversation-scroll', mobile: false },
    expected: { maxWidth: '100%', marginTop: '0px', paddingTop: '14px' },
  },
])('lays the frame out in full width on $name', ({ pane, expected }) => {
  container.className = pane.className
  if (pane.mobile) container.dataset['mobile'] = 'true'
  render({ type: 'user', text: scriptResult }, { isMobile: pane.mobile })

  const group = container.querySelector('.chat-command-result')
  const actions = container.querySelector('.message-actions')
  if (group === null || actions === null) {
    throw new Error('Expected a command result')
  }
  const styles = () => ({
    maxWidth: getComputedStyle(group).maxWidth,
    marginTop: getComputedStyle(actions).marginTop,
    paddingTop: getComputedStyle(actions).paddingTop,
  })
  expect(styles()).toEqual(expected)
})

it.each([
  {
    name: 'queued',
    undelivered: false,
    expected: { time: 'Queued', label: null, band: false },
  },
  {
    name: 'not delivered',
    undelivered: true,
    expected: {
      time: null,
      label: 'Command result, not delivered',
      band: true,
    },
  },
])('shows a $name command result', ({ undelivered, expected }) => {
  render(
    {
      type: 'queued_user',
      content: [{ type: 'text', text: scriptResult }],
      ...(undelivered ? { undelivered: true } : {}),
    },
    undelivered ? { undelivered: { state: 'resend' } } : {},
  )

  const actual = () => ({
    time: container.querySelector('.command-result-time')?.textContent ?? null,
    label:
      container.querySelector('.chat-user-group')?.getAttribute('aria-label') ??
      null,
    band: container.querySelector('.chat-undelivered-band') !== null,
  })
  expect(actual()).toEqual(expected)
})

it.each<{
  name: string
  message: Parameters<typeof render>[0]
  expected: { hasSender: boolean; image: boolean }
}>([
  {
    name: 'from another session',
    message: { type: 'user', text: scriptResult, from: 'Example session' },
    expected: { hasSender: true, image: false },
  },
  {
    name: 'with an image',
    message: {
      type: 'user_with_content',
      content: [
        { type: 'text', text: scriptResult },
        { type: 'image', source: imageSource, available: true },
      ],
    },
    expected: { hasSender: true, image: true },
  },
])('keeps the bubble of a command result $name', ({ message, expected }) => {
  render(message)

  const actual = () => ({
    frame: container.querySelector('.command-result') !== null,
    hasSender: container.querySelector('.chat-from') !== null,
    image: container.querySelector('img') !== null,
  })
  expect(actual()).toEqual({ frame: false, ...expected })
})

it('shows the local send time above a user message', () => {
  const timestamp = '2026-06-01T12:00:00Z'
  const localTime = formatMessageTime(timestamp, now) ?? 'invalid timestamp'
  render({
    type: 'user',
    text: 'Please rerun the example check.',
    timestamp,
  })

  expect(snapshot()).toEqual([
    {
      className: 'chat-from',
      text: `You · ${localTime}`,
      source: null,
    },
    {
      className: 'markdown-message chat-user-message',
      text: 'Please rerun the example check.',
      source: null,
    },
  ])
})

it('shows a copy toolbar inside a user message code block', () => {
  render({
    type: 'user',
    text: '```bash\nprintf example\n```',
    timestamp: '2026-06-01T12:00:00Z',
  })

  const message = container.querySelector('.chat-user-message')
  const snapshot = () => ({
    className: message?.className ?? null,
    language:
      message?.querySelector('.syntax-code-block-language')?.textContent ??
      null,
    copyLabel:
      message
        ?.querySelector('.syntax-code-block-copy-button')
        ?.getAttribute('aria-label') ?? null,
    code: message?.querySelector('pre')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    className: 'markdown-message chat-user-message',
    language: 'bash',
    copyLabel: 'Copy code',
    code: 'printf example\n',
  })
})

it('keeps a phone user message in place when its copy menu opens', () => {
  const message = {
    type: 'user',
    id: 'message-fixture',
    text: 'A message remains readable when its available width is stable. '.repeat(
      5,
    ),
  } as const
  const props = {
    isMobile: true,
    sessionId: 'session-fixture',
    messageActionsIndex: 0,
  }
  container.style.width = '360px'
  render(message, { ...props, messageActionsOpen: false })

  const body = container.querySelector<HTMLElement>('.chat-user-message')
  if (body === null) throw new Error('Expected a user message body')
  const bodyBefore = body.getBoundingClientRect()
  render(message, { ...props, messageActionsOpen: true })

  const bodyAfter = body.getBoundingClientRect()
  const messageActions =
    container.querySelector<HTMLElement>('.message-actions')
  const actual = JSON.stringify([
    messageActions?.dataset['menuOpen'] ?? null,
    bodyAfter.top - bodyBefore.top,
    bodyAfter.width - bodyBefore.width,
    bodyAfter.height - bodyBefore.height,
  ])
  expect(actual).toEqual(JSON.stringify(['true', 0, 0, 0]))
})

it('explains when an image fails to load', () => {
  render({
    type: 'user_with_content',
    content: [{ type: 'image', source: imageSource, available: true }],
  })

  act(() => {
    container.querySelector('img')?.dispatchEvent(new Event('error'))
  })

  expect(snapshot()).toEqual([
    { className: 'chat-from', text: 'You', source: null },
    {
      className: 'chat-image-unavailable',
      text: 'Image no longer available',
      source: null,
    },
  ])
})

it('loads user images lazily and decodes them asynchronously', () => {
  render({
    type: 'user_with_content',
    content: [{ type: 'image', source: imageSource, available: true }],
  })

  expect(imageAttributes()).toEqual({ loading: 'lazy', decoding: 'async' })
})

it('opens a prompt image in the modal lightbox', async () => {
  render({
    type: 'user_with_content',
    content: [{ type: 'image', source: imageSource, available: true }],
  })

  const enlarge = container.querySelector<HTMLButtonElement>(
    'button[aria-label="Enlarge Attached image"]',
  )
  if (enlarge === null) throw new Error('Expected the prompt image button')
  await act(async () => userEvent.click(enlarge))

  expect(getImageLightboxState()).toEqual({
    open: true,
    isModal: true,
    imageAlt: 'Attached image',
  })
})

it('explains when an image is already unavailable', () => {
  render({
    type: 'user_with_content',
    content: [{ type: 'image', source: imageSource, available: false }],
  })

  expect(snapshot()).toEqual([
    { className: 'chat-from', text: 'You', source: null },
    {
      className: 'chat-image-unavailable',
      text: 'Image no longer available',
      source: null,
    },
  ])
})

it('renders a non-image attachment by its filename in message order', () => {
  render({
    type: 'user_with_content',
    content: [
      { type: 'text', text: 'Inspect this document.' },
      { type: 'file', name: 'sample-layout.html' },
    ],
  })

  expect(snapshot()).toEqual([
    { className: 'chat-from', text: 'You', source: null },
    {
      className: 'markdown-message chat-user-message',
      text: 'Inspect this document.',
      source: null,
    },
    {
      className: 'chat-user-file',
      text: 'sample-layout.html',
      source: null,
    },
  ])
})

it('renders a text-only user message', () => {
  render({ type: 'user', text: 'Please rerun the example check.' })

  expect(snapshot()).toEqual([
    { className: 'chat-from', text: 'You', source: null },
    {
      className: 'markdown-message chat-user-message',
      text: 'Please rerun the example check.',
      source: null,
    },
  ])
})

it('offers Claude rewind modes and passes the selected message time', async () => {
  const rewindCalls: Array<[string, RewindMode, string, string?]> = []
  const onRewind = vi.fn((...args: [string, RewindMode, string, string?]) => {
    rewindCalls.push(args)
    return Promise.resolve(true)
  })
  render(
    {
      type: 'user',
      text: 'Review this request again.',
      rewindId: 'fixture-user-message',
      timestamp: '2026-06-01T12:00:00Z',
    },
    {
      canRewind: true,
      sessionEngine: 'claude',
      rewindMenuOpen: true,
      onRewind,
    },
  )

  const options = Array.from(
    container.querySelectorAll<HTMLButtonElement>('.chat-rewind-menu button'),
    (button) => button.textContent,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.chat-rewind-menu button')
      ?.click()
  })
  await act(async () => {
    await Promise.resolve()
  })

  const rewindInteraction = () => ({ options, calls: rewindCalls })
  expect(rewindInteraction()).toEqual({
    options: ['Conversation and code', 'Conversation only', 'Code only'],
    calls: [
      [
        'fixture-user-message',
        'conversation_and_code',
        'Review this request again.',
        '2026-06-01T12:00:00Z',
      ],
    ],
  })
})

it('offers only conversation rewind for Codex messages', () => {
  render(
    {
      type: 'user',
      text: 'Review this request again.',
      rewindId: 'fixture-user-message',
    },
    {
      canRewind: true,
      sessionEngine: 'codex',
      rewindMenuOpen: true,
    },
  )

  expect(
    Array.from(
      container.querySelectorAll<HTMLButtonElement>('.chat-rewind-menu button'),
      (button) => button.textContent,
    ),
  ).toEqual(['Conversation only'])
})

it('shows the defined popover and hover surfaces in the rewind menu', async () => {
  render(
    {
      type: 'user',
      text: 'Review this request again.',
      rewindId: 'fixture-user-message',
    },
    {
      canRewind: true,
      sessionEngine: 'claude',
      rewindMenuOpen: true,
    },
  )

  const menu = container.querySelector<HTMLElement>('.chat-rewind-menu-options')
  const button = container.querySelector<HTMLButtonElement>(
    '.chat-rewind-menu-options button',
  )
  if (menu === null || button === null) {
    throw new Error('Expected rewind menu and option to render')
  }

  await userEvent.hover(button)

  const menuStyles = () => ({
    backgroundColor: getComputedStyle(menu).backgroundColor,
    boxShadow: getComputedStyle(menu).boxShadow,
    hoverBackgroundColor: getComputedStyle(button).backgroundColor,
  })
  expect(menuStyles()).toEqual({
    backgroundColor: 'rgb(31, 31, 31)',
    boxShadow: 'none',
    hoverBackgroundColor: 'rgb(38, 38, 38)',
  })
})
