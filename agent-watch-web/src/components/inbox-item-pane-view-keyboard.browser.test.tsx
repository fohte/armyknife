import '#index.css'

import { act, type ComponentProps, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { InboxItemPaneView } from '#components/inbox-item-pane-view'
import { MessageComposer } from '#components/message-composer'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { SettledOutcome } from '#components/settled-outcome'
import type { ChatItem } from '#types'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  // The height left above the keyboard.
  container = document.createElement('div')
  container.style.cssText =
    'display:flex;flex-direction:column;width:390px;height:508px'
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

const todo: ChatItem = {
  type: 'todo',
  seq: 8,
  title: 'Sample task',
  detail: null,
  completed: false,
  resolution: null,
  comment: null,
}

const settledOutcome: SettledOutcome = {
  kind: 'To-do',
  word: 'done',
  at: '2020-01-01T10:20:00',
  card: { choice: null, answers: null },
}

const skills = Array.from({ length: 8 }, (_, index) => ({
  name: `sample-${String(index + 1)}`,
  description: 'A sample skill',
}))

const attachments = Array.from({ length: 8 }, (_, index) => ({
  id: `sample-${String(index)}`,
  name: `sample-${String(index)}.txt`,
  size: 1,
  previewUrl: null,
}))

function lines(count: number) {
  return Array.from(
    { length: count },
    (_, index) => `Sample line ${String(index + 1)}`,
  ).join('\n')
}

type FooterProps = {
  initialDraft: string
  attached: boolean
  sending: boolean
}

function Footer({ initialDraft, attached, sending }: FooterProps) {
  const [draft, setDraft] = useState(initialDraft)
  return (
    <>
      <p className="conversation-error" role="status">
        Sample warning
      </p>
      <MessageComposer
        draft={draft}
        placeholder="Reply to this session"
        disabled={false}
        isSending={sending}
        isProcessingAttachments={false}
        isMobile
        canInterrupt={false}
        attachments={attached ? attachments : []}
        engine="claude"
        skills={skills}
        onDraftChange={setDraft}
        onKeyDown={() => undefined}
        onPasteFiles={() => undefined}
        onRemoveAttachment={() => undefined}
        onSend={() => undefined}
        onInterrupt={() => undefined}
      />
      <p className="conversation-error" role="alert">
        {'Sample error '.repeat(40)}
      </p>
    </>
  )
}

async function nextFrames() {
  await act(async () => {
    await new Promise((resolve) => {
      window.requestAnimationFrame(() => window.requestAnimationFrame(resolve))
    })
  })
}

type RenderOptions = Partial<FooterProps> & {
  card?: ChatItem
  settled?: SettledOutcome | null
  onAction?: ComponentProps<typeof InboxItemPaneView>['cardProps']['onAction']
  onOpenConversation?: () => void
}

async function render({
  card = todo,
  initialDraft = '',
  attached = false,
  sending = false,
  settled = null,
  onAction = () => Promise.resolve(true),
  onOpenConversation = () => undefined,
}: RenderOptions = {}) {
  const session = sessionWaitingForCritReview('fixture-inbox-keyboard')
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <InboxItemPaneView
        item={{
          key: 'sample-item',
          session,
          waiting: {
            kind: 'Todo',
            seq: 8,
            title: 'Sample task',
            since: '2020-01-01T10:00:00',
          },
        }}
        onBack={() => undefined}
        notice={<div className="update-notice">Sample notice</div>}
        position={{ number: 1, total: 2 }}
        onOpenConversation={onOpenConversation}
        onOpenReview={() => undefined}
        content={{ card: { message: card }, latestReply: null }}
        settled={settled}
        cardProps={{
          actions: {
            message: true,
            answerQuestion: true,
            permission: { approve: true, reject: true },
            interrupt: true,
            openInTerminal: true,
            rewind: false,
          },
          actionsReady: true,
          openInTerminalStatus: null,
          onAction,
          onOpenInTerminal: () => undefined,
          onSelectSession: () => undefined,
        }}
        restartBand={
          <div className="conversation-restart-pending">Sample restart</div>
        }
        footer={
          <Footer
            initialDraft={initialDraft}
            attached={attached}
            sending={sending}
          />
        }
      />,
    )
  })
  await nextFrames()
}

function find(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

const message = 'textarea[aria-label="Message"]'
const comment = '.chat-todo-comment'

function textarea() {
  const element = find(message)
  if (!(element instanceof HTMLTextAreaElement)) {
    throw new Error('Missing the message field')
  }
  return element
}

async function focus(selector: string) {
  act(() => {
    find(selector).focus()
  })
  await nextFrames()
}

async function blur() {
  act(() => {
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur()
    }
  })
  await nextFrames()
}

async function click(selector: string) {
  await act(async () => {
    await userEvent.click(find(selector))
  })
  await nextFrames()
}

const parts = {
  header: '.inbox-item-pane-header',
  notice: '.update-notice',
  item: '.inbox-item-pane-scroll',
  restartBand: '.conversation-restart-pending',
  settledBand: '.settled-band',
  warning: '.conversation-error[role="status"]',
  composer: '.conversation-composer',
  error: '.conversation-error[role="alert"]',
}

function shown() {
  return Object.entries(parts).flatMap(([name, selector]) =>
    container.querySelector(selector)?.checkVisibility() === true ? [name] : [],
  )
}

const atRest = [
  'header',
  'notice',
  'item',
  'restartBand',
  'warning',
  'composer',
  'error',
]
const settledAtRest = [
  'header',
  'notice',
  'item',
  'restartBand',
  'settledBand',
  'warning',
  'composer',
  'error',
]

it.each([
  {
    name: 'the reply',
    field: message,
    settled: null,
    rest: atRest,
    typing: ['item', 'warning', 'composer', 'error'],
  },
  {
    name: 'a comment',
    field: comment,
    settled: null,
    rest: atRest,
    typing: ['item', 'warning', 'error'],
  },
  {
    name: 'the reply of a settled item',
    field: message,
    settled: settledOutcome,
    rest: settledAtRest,
    typing: ['item', 'settledBand', 'warning', 'composer', 'error'],
  },
  {
    name: 'a comment of a settled item',
    field: comment,
    settled: settledOutcome,
    rest: settledAtRest,
    typing: ['item', 'settledBand', 'warning', 'error'],
  },
])(
  'keeps what is needed to type $name, then shows the rest again',
  async ({ field, settled, rest, typing }) => {
    await render({ settled })
    const before = shown()
    await focus(field)
    const during = shown()
    await blur()
    const states = () => ({ before, during, after: shown() })

    expect(states()).toEqual({ before: rest, during: typing, after: rest })
  },
)

it('grows a long reply to what the keyboard leaves and back', async () => {
  await render({
    initialDraft: lines(40),
    attached: true,
    sending: true,
    settled: settledOutcome,
  })
  const textHeight = () => textarea().getBoundingClientRect().height
  const resting = textHeight()
  await focus(message)

  const fits = (selector: string) => {
    const bounds = container.getBoundingClientRect()
    const box = find(selector).getBoundingClientRect()
    return box.top >= bounds.top && box.bottom <= bounds.bottom
  }
  const padding = () => {
    const style = getComputedStyle(find(parts.composer))
    return [
      style.paddingTop,
      style.paddingRight,
      style.paddingBottom,
      style.paddingLeft,
    ]
  }
  const typing = {
    grown: textHeight() > resting,
    fits: [
      parts.settledBand,
      parts.warning,
      parts.composer,
      '.composer-status',
      parts.error,
    ].map(fits),
    padding: padding(),
    textScrolls: textarea().scrollHeight > textarea().clientHeight,
  }
  await blur()
  const states = () => ({ ...typing, closed: textHeight() === resting })

  expect(states()).toEqual({
    grown: true,
    fits: [true, true, true, true, true],
    padding: ['10px', '10px', '10px', '10px'],
    textScrolls: true,
    closed: true,
  })
})

it('offers every skill within the screen over a tall reply', async () => {
  await render({ initialDraft: `${lines(40)} `, settled: settledOutcome })
  await focus(message)
  act(() => {
    textarea().setSelectionRange(
      textarea().value.length,
      textarea().value.length,
    )
  })
  await act(async () => {
    await userEvent.keyboard('/')
  })
  await nextFrames()

  const list = find('.composer-skill-suggestions')
  const bounds = container.getBoundingClientRect()
  const box = list.getBoundingClientRect()
  const before = {
    fits: box.top >= bounds.top && box.bottom <= bounds.bottom,
    threeOptions:
      list.clientHeight >=
      Array.from(list.querySelectorAll('[role="option"]'))
        .slice(0, 3)
        .reduce(
          (total, option) => total + option.getBoundingClientRect().height,
          0,
        ),
  }
  await click('li:last-child > [role="option"]')

  const actual = () => ({ before, value: textarea().value })
  expect(actual()).toEqual({
    before: { fits: true, threeOptions: true },
    value: `${lines(40)} /sample-8 `,
  })
})

it('does what a button of the item does on one press while replying', async () => {
  const onOpenConversation = vi.fn()
  await render({ onOpenConversation })
  await focus(message)
  await click('button.inbox-item-pane-link')

  const actual = () => ({
    calls: onOpenConversation.mock.calls.length,
    focused: document.activeElement === textarea(),
  })
  expect(actual()).toEqual({ calls: 1, focused: true })
})

it('closes the keyboard once an answer of the card is sent', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  await render({ onAction })
  await click(comment)
  await act(async () => {
    await userEvent.keyboard('Sample comment')
  })
  await click('.chat-todo-footer .aw-button--primary')

  const actual = () => ({
    calls: onAction.mock.calls.length,
    typing: document.activeElement?.matches('textarea'),
    shown: shown(),
  })
  expect(actual()).toEqual({ calls: 1, typing: false, shown: atRest })
})

it.each([
  { name: 'the reply', field: message, kept: false },
  { name: 'a comment', field: comment, kept: true },
])(
  'keeps the keyboard on a press of plain text while typing $name: $kept',
  async ({ field, kept }) => {
    await render()
    await focus(field)
    await click('.inbox-item-pane-meta')

    expect(document.activeElement === find(field)).toBe(kept)
  },
)

const question: ChatItem = {
  type: 'question',
  requestId: 'sample-question',
  questions: [
    {
      question: 'Which sample result should be kept?',
      choices: [{ label: 'First result', description: 'A sample result.' }],
      multi_select: false,
      answer: null,
    },
  ],
}

const proposal: ChatItem = {
  type: 'proposal',
  seq: 7,
  title: 'Sample proposal',
  summary: 'Select one sample option.',
  options: [
    {
      label: 'First option',
      description: 'A sample option.',
      pros: [],
      cons: [],
      recommended: false,
    },
  ],
  answer: null,
  resolved: false,
  resolution: null,
  comment: null,
}

it.each([
  {
    name: 'the description of a choice',
    card: question,
    target: '.chat-question-choice-description',
    done: { calls: 1, selected: false },
  },
  {
    name: 'the description of an option',
    card: proposal,
    target: '.chat-proposal-option-description',
    done: { calls: 0, selected: true },
  },
])(
  'does what $name does on one press while replying',
  async ({ card, target, done }) => {
    const onAction = vi.fn(() => Promise.resolve(true))
    await render({ card, onAction })
    await focus(message)
    await click(target)

    const actual = () => ({
      calls: onAction.mock.calls.length,
      selected:
        container.querySelector('.chat-proposal-option input:checked') !== null,
      focused: document.activeElement === textarea(),
    })
    expect(actual()).toEqual({ ...done, focused: true })
  },
)
