import {
  act,
  type ReactNode,
  StrictMode,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import type { AgentUsage } from '#agent-usage'
import {
  AsyncActionFeedbackProvider,
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import {
  AgentUsageProvider,
  useAgentUsageContext,
} from '#components/agent-usage-context'
import { renderConversationMessage } from '#components/conversation-message'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { ConversationPane } from '#components/conversation-pane'
import { ConversationPaneView } from '#components/conversation-pane-view'
import {
  clearOffscreenConversationScrollCompensation,
  type ConversationAnchorSpacing,
  readConversationChildLayout,
} from '#components/conversation-scroll-anchor'
import { InboxConversationPanes } from '#components/inbox-conversation-panes'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { formatMessageTime } from '#components/message-time'
import { ownEntries } from '#components/own-message-list'
import { SessionConversationCacheProvider } from '#components/session-conversation-cache'
import { UNTITLED_SESSION_TITLE } from '#components/session-heading'
import { SessionInfoSheetSummary } from '#components/session-info-sheet-summary'
import { clearSessionAttachments } from '#components/use-composer-message'
import { useConversationMessageHighlight } from '#components/use-conversation-message-highlight'
import { useConversationPaneActionsData } from '#components/use-conversation-pane-actions-data'
import { useConversationPaneResumeRetry } from '#components/use-conversation-pane-resume-retry'
import { useConversationPanels } from '#components/use-conversation-panels'
import type { OwnMessageSource } from '#components/use-own-message-move'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import { useSessionLinkTargets } from '#session-link-targets'
import {
  SessionOperationProvider,
  useSessionOperations,
} from '#session-operation-context'
import type {
  BackgroundTask,
  ChatItem,
  ConversationResponse,
  PendingCard,
  RewindMode,
  Session,
  SessionActions,
  SessionTask,
  SessionTreeNode,
} from '#types'

type PendingPermissionAction = NonNullable<
  Parameters<typeof ConversationPaneView>[0]['pendingPermissionActions']
>[string]

const { optimizeImageAttachmentMock } = vi.hoisted(() => ({
  optimizeImageAttachmentMock: vi.fn<(file: File) => Promise<File>>(),
}))

vi.mock('#lib/image-attachment', () => ({
  optimizeImageAttachment: optimizeImageAttachmentMock,
}))

vi.mock('#components/conversation-message', async (importOriginal) => {
  const original =
    await importOriginal<typeof import('#components/conversation-message')>()
  return {
    ...original,
    renderConversationMessage: vi.fn(original.renderConversationMessage),
  }
})

vi.mock('#components/use-session-work-type', async () => {
  const { createEmptySessionWorkType } =
    await import('#components/use-session-work-type-fixtures.test')
  return { useSessionWorkType: createEmptySessionWorkType }
})

class FakeTranscriptEventSource {
  private readonly listeners = new Map<string, Set<EventListener>>()
  closed = false

  constructor(readonly url: string) {}

  addEventListener(type: string, listener: EventListener) {
    const listeners = this.listeners.get(type) ?? new Set<EventListener>()
    listeners.add(listener)
    this.listeners.set(type, listeners)
  }

  removeEventListener(type: string, listener: EventListener) {
    this.listeners.get(type)?.delete(listener)
  }

  close() {
    this.closed = true
  }

  emitMessage() {
    const event = new MessageEvent('message', { data: '' })
    for (const listener of this.listeners.get('message') ?? []) {
      listener(event)
    }
  }
}

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Choose a retry policy',
  preview: null,
  elapsedSeconds: 0,
  unread: true,
  task: null,
  repo: 'example/service',
  project: 'service refresh',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

it('does not confirm pending operations from another session during an actions refresh', async () => {
  const foreignSessionId = 'other-session'
  const pendingOperations = [
    {
      id: 1,
      operation: {
        type: 'permission',
        sessionId: foreignSessionId,
        action: 'approve',
        requestId: 'foreign-permission',
      },
      status: 'sent',
    },
    {
      id: 2,
      operation: {
        type: 'answer',
        sessionId: foreignSessionId,
        requestId: 'foreign-question',
        answers: { 'Which option?': 'First option' },
      },
      status: 'sent',
    },
    {
      id: 3,
      operation: {
        type: 'proposal_answer',
        sessionId: foreignSessionId,
        seq: 5,
        choice: 0,
        comment: null,
      },
      status: 'sent',
    },
    {
      id: 4,
      operation: {
        type: 'todo_resolve',
        sessionId: foreignSessionId,
        seq: 6,
        resolution: 'completed',
        comment: null,
      },
      status: 'sent',
    },
  ] satisfies ReturnType<typeof useSessionOperations>['pendingOperations']
  const emptyConversation: ConversationResponse = {
    messages: [],
    backgroundTasks: [],
    start: 0,
    total: 0,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
  }
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(jsonResponse(actions)),
  )
  const confirm = vi.fn<ReturnType<typeof useSessionOperations>['confirm']>()
  const refreshFinished = vi.fn()
  const setError = vi.fn<(message: string | null) => void>()
  vi.stubGlobal('fetch', fetcher)

  function ActionsRefreshHarness() {
    const currentSessionId = useRef(session.id)
    const conversationRef = useRef(emptyConversation)
    const messageError = useRef<string | null>(null)
    const { refreshActions } = useConversationPaneActionsData({
      sessionId: session.id,
      currentSessionId,
      conversationRef,
      pendingOperations,
      messageError,
      confirm,
      setError,
    })
    useEffect(() => {
      void refreshActions().then(refreshFinished)
    }, [refreshActions])
    return null
  }

  root = createRoot(container)
  act(() => {
    root?.render(<ActionsRefreshHarness />)
  })
  const refreshCompleted = await waitForState(
    () => refreshFinished.mock.calls.length === 1,
  )
  if (!refreshCompleted)
    throw new Error('Expected the actions refresh to finish')

  function getRefreshResult() {
    return {
      requests: fetcher.mock.calls.map(([input, init]) => ({
        url: requestUrl(input),
        method: init?.method ?? 'GET',
      })),
      confirmedOperations: confirm.mock.calls.map(([operation]) => ({
        type: operation.type,
        sessionId: operation.sessionId,
      })),
    }
  }
  expect(getRefreshResult()).toEqual({
    requests: [{ url: '/api/sessions/sample-session/actions', method: 'GET' }],
    confirmedOperations: [],
  })
})

it('retries a stuck resume through the session operation and Activity flow', async () => {
  let startup: 'stuck' | 'pending' = 'stuck'
  const retryCompletions: Array<() => void> = []
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(
        jsonResponse({
          ...endedActions,
          startup,
          startupAt: '2026-01-01T05:32:00.000Z',
        }),
      )
    }
    if (url.endsWith('/resume/retry')) {
      return new Promise<Response>((resolve) => {
        retryCompletions.push(() => {
          startup = 'pending'
          resolve(jsonResponse({ ok: true }))
        })
      })
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetchMock)

  function RetryHarness() {
    const feedback = useOptionalAsyncActionFeedback()
    const { pendingOperations } = useSessionOperations()
    return (
      <>
        <output data-testid="retry-operation">
          {feedback?.actions
            .map(({ kind, status }) => `${kind}:${status}`)
            .join('|') ?? ''}
        </output>
        <output data-testid="pending-operation">
          {pendingOperations.map(({ operation }) => operation.type).join('|')}
        </output>
        <ConversationPane
          session={endedSession}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          shouldSkipSessionTreeFetch
          onSelectSession={() => undefined}
          onClose={() => undefined}
        />
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <SessionOperationProvider>
          <RetryHarness />
        </SessionOperationProvider>
      </AsyncActionFeedbackProvider>,
    )
  })
  const retryReady = await waitForState(() =>
    Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.stuck-session-band-actions button',
      ),
    ).some((button) => button.textContent === 'Retry'),
  )
  if (!retryReady) throw new Error('Expected the stuck session Retry button')
  const retryButton = requireElement(
    Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.stuck-session-band-actions button',
      ),
    ).find((button) => button.textContent === 'Retry') ?? null,
  )
  await userEvent.click(retryButton)
  const requestStarted = await waitForState(() =>
    fetchMock.mock.calls.some(([input]) =>
      requestUrl(input).endsWith('/resume/retry'),
    ),
  )
  if (!requestStarted) throw new Error('Expected the resume retry request')
  const retryDisabledDuringRequest = retryButton.disabled
  if (retryCompletions.length === 0) {
    throw new Error('Expected a pending retry request')
  }
  for (const complete of retryCompletions) complete()
  const retryCompleted = await waitForState(
    () =>
      container.querySelector('[data-testid="retry-operation"]')
        ?.textContent === 'resume_retry:resumeRetried',
  )
  if (!retryCompleted) throw new Error('Expected the resume retry result')

  const retryResult = () => ({
    retryRequests: fetchMock.mock.calls
      .map(([input, init]) => ({
        url: requestUrl(input),
        method: init?.method ?? 'GET',
      }))
      .filter(({ url }) => url.endsWith('/resume/retry')),
    activity: container.querySelector('[data-testid="retry-operation"]')
      ?.textContent,
    pendingOperation: container.querySelector(
      '[data-testid="pending-operation"]',
    )?.textContent,
    retryDisabledDuringRequest,
  })
  expect(retryResult()).toEqual({
    retryRequests: [
      { url: '/api/sessions/sample-session/resume/retry', method: 'POST' },
    ],
    activity: 'resume_retry:resumeRetried',
    pendingOperation: '',
    retryDisabledDuringRequest: true,
  })
})

it('refreshes actions when the retry request fails', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      jsonResponse({ error: 'session startup is not stuck' }, 409),
    ),
  )
  vi.stubGlobal('fetch', fetchMock)
  const refreshActions = vi.fn<() => Promise<boolean>>().mockResolvedValue(true)

  function RetryFailureHarness() {
    const { run } = useSessionOperations()
    const [outcome, setOutcome] = useState('pending')
    const { retryResume } = useConversationPaneResumeRetry({
      sessionId: 'sample-session',
      sessionTitle: 'Choose a retry policy',
      refreshActions,
      setError: () => {},
      run,
    })

    return (
      <>
        <button
          type="button"
          onClick={() => {
            void retryResume().then((result) => {
              setOutcome(String(result))
            })
          }}
        >
          Retry
        </button>
        <output data-testid="retry-outcome">{outcome}</output>
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <RetryFailureHarness />
      </SessionOperationProvider>,
    )
  })
  const retryButton = requireElement(
    container.querySelector<HTMLButtonElement>('button'),
  )
  await userEvent.click(retryButton)
  const completed = await waitForState(
    () =>
      container.querySelector('[data-testid="retry-outcome"]')?.textContent ===
      'false',
  )
  if (!completed) throw new Error('Expected the failed retry result')

  const retryFailureResult = () => ({
    requests: fetchMock.mock.calls.map(([input, init]) => ({
      url: requestUrl(input),
      method: init?.method ?? 'GET',
    })),
    refreshCalls: refreshActions.mock.calls.length,
    outcome: container.querySelector('[data-testid="retry-outcome"]')
      ?.textContent,
  })
  expect(retryFailureResult()).toEqual({
    requests: [
      { url: '/api/sessions/sample-session/resume/retry', method: 'POST' },
    ],
    refreshCalls: 1,
    outcome: 'false',
  })
})

const codexTerminalActions: SessionActions = {
  message: true,
  answerQuestion: false,
  permission: { approve: false, reject: false },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const endedSession: Session = {
  ...session,
  updatedAt: '2026-01-01T05:32:00.000Z',
}

const endedActions: SessionActions = {
  ...actions,
  message: false,
  answerQuestion: false,
  resume: true,
  interrupt: false,
}

const legacyEndedActions: SessionActions = {
  ...actions,
  message: false,
  answerQuestion: false,
  interrupt: false,
}

const questionPrompt = {
  header: 'Cache policy',
  question: 'Which cache window should be used?',
  choices: [{ label: 'Window A' }, { label: 'Window B' }],
  multi_select: false,
  answer: null,
}

const question: ChatItem = {
  type: 'question',
  requestId: 'ask-request-main',
  questions: [questionPrompt],
}

const proposal: ChatItem = {
  type: 'proposal',
  seq: 3,
  title: 'When should the setting take effect?',
  summary: 'Choose how the change is introduced.',
  options: [
    {
      label: 'Use the existing flow',
      description: 'Explain the change before applying it.',
      pros: ['Small change'],
      cons: ['Adds one step'],
      recommended: true,
    },
    {
      label: 'Show the choice earlier',
      description: null,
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

function messagesResponse(
  messages: ChatItem[],
  backgroundTasks: BackgroundTask[] = [],
  metadata: {
    start: number
    total: number
    epoch?: string
    olderCursor?: string
    epochReset?: boolean
    stableStart?: number
    stableEnd?: number
    stableDigest?: string
    hasUnansweredProposal?: boolean
    activeQuestionIndex?: number | null
    messageImageSources?: Record<string, Record<string, string | null>>
    pendingDescendantCards?: PendingCard[]
  } = { start: 0, total: messages.length },
) {
  const activeQuestionIndex = messages.findLastIndex(
    (message) => message.type === 'question',
  )
  return {
    messages,
    ...(metadata.pendingDescendantCards === undefined
      ? {}
      : { pendingDescendantCards: metadata.pendingDescendantCards }),
    backgroundTasks,
    ...(metadata.epoch === undefined ? {} : { epoch: metadata.epoch }),
    ...(metadata.olderCursor === undefined
      ? {}
      : { olderCursor: metadata.olderCursor }),
    ...(metadata.epochReset === undefined
      ? {}
      : { epochReset: metadata.epochReset }),
    start: metadata.start,
    total: metadata.total,
    ...(metadata.stableStart === undefined
      ? {}
      : { stableStart: metadata.stableStart }),
    ...(metadata.stableEnd === undefined
      ? {}
      : { stableEnd: metadata.stableEnd }),
    ...(metadata.stableDigest === undefined
      ? {}
      : { stableDigest: metadata.stableDigest }),
    ...(metadata.messageImageSources === undefined
      ? {}
      : { messageImageSources: metadata.messageImageSources }),
    hasUnansweredProposal:
      metadata.hasUnansweredProposal ??
      messages.some(
        (message) =>
          message.type === 'proposal' &&
          message.answer === null &&
          !message.resolved,
      ),
    activeQuestionIndex:
      metadata.activeQuestionIndex === undefined
        ? activeQuestionIndex < 0
          ? null
          : metadata.start + activeQuestionIndex
        : metadata.activeQuestionIndex,
  }
}

function normalizeQueuedMessagePostBody(body: BodyInit | null | undefined) {
  if (typeof body !== 'string') return body
  const parsed: unknown = JSON.parse(body)
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    return body
  }
  const messageId: unknown = Reflect.get(parsed, 'messageId')
  if (typeof messageId !== 'string') return body
  return JSON.stringify({ ...parsed, messageId: '<message-id>' })
}

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })
}

function requestUrl(input: RequestInfo | URL) {
  if (typeof input === 'string') return input
  return input instanceof URL ? input.href : input.url
}

// Keeps the request for the list of own messages out of a fetcher that answers
// by call order, or whose calls are compared as a whole.
function stubFetchBesideOwnMessages(fetcher: typeof fetch) {
  vi.stubGlobal('fetch', ((input, init) =>
    requestUrl(input).includes('/own-messages?')
      ? Promise.resolve(jsonResponse({ count: 0, messages: [] }))
      : fetcher(input, init)) satisfies typeof fetch)
}

const permission: ChatItem = {
  type: 'permission',
  requestId: 'permission-request-main',
  tool: 'Shell',
  description: 'Run the formatter on changed files.',
}

const otherPermission: ChatItem = {
  type: 'permission',
  requestId: 'permission-request-subagent',
  tool: 'Subagent sample-agent',
  description: 'Waiting for permission approval.',
}

const permissionDenied: ChatItem = {
  type: 'permission_denied',
  seq: 7,
  toolUseId: 'fixture-denied-tool-call',
  tool: 'Shell',
  inputSummary: 'Run the fictional cleanup command.',
  reason: 'The operation is not allowed.',
  retryable: false,
  resolved: false,
  resolution: null,
}
let container: HTMLDivElement
let root: Root | null = null
const renderedSessionIds = new Set<string>()
const originalExecCommand = Object.getOwnPropertyDescriptor(
  document,
  'execCommand',
)
const originalClipboard = Object.getOwnPropertyDescriptor(
  navigator,
  'clipboard',
)
const originalVisibilityState = Object.getOwnPropertyDescriptor(
  document,
  'visibilityState',
)
type ActionHandler = (
  action: string,
  payload?: Record<string, unknown>,
) => Promise<boolean>

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

function LinkedMessageHighlightHarness({
  messages,
  onConsumed,
  linkedMessageId = 'fixture-linked-message',
  linkedMessageLookupFailed = false,
  linkedMessageLookupPending = false,
}: {
  messages: readonly ChatItem[]
  onConsumed: () => void
  linkedMessageId?: string
  linkedMessageLookupFailed?: boolean
  linkedMessageLookupPending?: boolean
}) {
  const scrollRef = useRef<HTMLDivElement>(null)
  useConversationMessageHighlight({
    sessionId: 'fixture-session',
    loading: false,
    linkedMessageLookupFailed,
    linkedMessageLookupPending,
    linkedMessage: {
      id: linkedMessageId,
      onConsumed,
    },
    messages,
    scrollRef,
    placeOwnMessage: () => undefined,
  })
  return (
    <div ref={scrollRef}>
      {messages.map((message) =>
        'id' in message ? (
          <article key={message.id} data-message-id={message.id} />
        ) : message.type === 'todo' ? (
          <article
            key={message.seq}
            data-conversation-card-id={JSON.stringify([
              'fixture-session',
              'todo',
              message.seq,
            ])}
          />
        ) : null,
      )}
    </div>
  )
}

function renderLinkedMessageHighlight(
  messages: readonly ChatItem[],
  onConsumed: () => void,
  strictMode = false,
  linkedMessageLookupFailed = false,
  linkedMessageLookupPending = false,
) {
  root ??= createRoot(container)
  act(() => {
    const harness = (
      <LinkedMessageHighlightHarness
        messages={messages}
        onConsumed={onConsumed}
        linkedMessageLookupFailed={linkedMessageLookupFailed}
        linkedMessageLookupPending={linkedMessageLookupPending}
      />
    )
    root?.render(strictMode ? <StrictMode>{harness}</StrictMode> : harness)
  })
}

function repositoryNameMinimumMatchesTextLimit(repositoryName: HTMLElement) {
  const text = repositoryName.firstChild
  if (!(text instanceof Text)) return false

  const expectedMinimum = document.createElement('span')
  expectedMinimum.style.font = window.getComputedStyle(repositoryName).font
  expectedMinimum.style.minWidth = `${String(Math.min(text.length, 10))}ch`
  document.body.append(expectedMinimum)
  const expectedWidth = window.getComputedStyle(expectedMinimum).minWidth
  expectedMinimum.remove()

  return window.getComputedStyle(repositoryName).minWidth === expectedWidth
}

function stubResizeObserver() {
  const observers: Array<{
    callback: ResizeObserverCallback
    targets: Set<Element>
    instance: ResizeObserver
  }> = []
  class ControlledResizeObserver implements ResizeObserver {
    private readonly record: (typeof observers)[number]

    constructor(callback: ResizeObserverCallback) {
      this.record = { callback, targets: new Set(), instance: this }
      observers.push(this.record)
    }

    observe(target: Element) {
      this.record.targets.add(target)
    }

    unobserve(target: Element) {
      this.record.targets.delete(target)
    }

    disconnect() {
      this.record.targets.clear()
    }
  }
  vi.stubGlobal('ResizeObserver', ControlledResizeObserver)

  return (target: Element, height = target.getBoundingClientRect().height) => {
    const bounds = target.getBoundingClientRect()
    const size = { inlineSize: bounds.width, blockSize: height }
    for (const observer of observers) {
      if (!observer.targets.has(target)) continue
      observer.callback(
        [
          {
            target,
            contentRect: new DOMRectReadOnly(
              bounds.x,
              bounds.y,
              bounds.width,
              height,
            ),
            borderBoxSize: [size],
            contentBoxSize: [size],
            devicePixelContentBoxSize: [size],
          },
        ],
        observer.instance,
      )
    }
  }
}

function mockScrollDimensions(
  scroll: HTMLDivElement,
  initialHeight: number,
  clientHeight: number,
) {
  let height = initialHeight
  Object.defineProperties(scroll, {
    scrollHeight: { configurable: true, get: () => height },
    clientHeight: { configurable: true, value: clientHeight },
    scrollTop: { configurable: true, writable: true, value: 0 },
  })
  return (nextHeight: number) => {
    height = nextHeight
  }
}

function mockConversationChildRects(scroll: HTMLDivElement) {
  const originalGetBoundingClientRect: (this: HTMLElement) => DOMRect =
    Reflect.get(HTMLElement.prototype, 'getBoundingClientRect')
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(
    function (this: HTMLElement) {
      if (this === scroll) return new DOMRect(0, 0, 900, 100)
      const index = Array.from(scroll.children).indexOf(this)
      return index >= 0
        ? new DOMRect(0, 24 + index * 74 - scroll.scrollTop, 900, 60)
        : Reflect.apply(originalGetBoundingClientRect, this, [])
    },
  )
}

function mockAssistantMessageLayout(scroll: HTMLDivElement) {
  Object.defineProperties(scroll, {
    scrollHeight: {
      configurable: true,
      get: () =>
        100 + container.querySelectorAll('.chat-assistant-message').length * 40,
    },
    clientHeight: { configurable: true, value: 100 },
    scrollTop: { configurable: true, writable: true, value: 0 },
  })
  const originalGetBoundingClientRect: (this: HTMLElement) => DOMRect =
    Reflect.get(HTMLElement.prototype, 'getBoundingClientRect')
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(
    function (this: HTMLElement) {
      if (this === scroll) return new DOMRect(0, 0, 900, 100)
      const index = Array.from(
        container.querySelectorAll('.chat-assistant-message'),
      ).indexOf(this)
      return index >= 0
        ? new DOMRect(0, 24 + index * 40 - scroll.scrollTop, 900, 40)
        : Reflect.apply(originalGetBoundingClientRect, this, [])
    },
  )
}

function isLinkedWindowOpen() {
  return container.querySelector('[data-linked-window]') !== null
}

function scrollToPosition(scroll: HTMLDivElement, scrollTop: number) {
  act(() => {
    scroll.scrollTop = scrollTop
    scroll.dispatchEvent(new Event('scroll'))
  })
}

function scrollMessageGapIntoView() {
  const gap = container.querySelector<HTMLElement>('.conversation-message-gap')
  const scrollRoot = gap?.closest('.conversation-scroll')
  if (gap === null || scrollRoot === null || scrollRoot === undefined) {
    throw new Error('The conversation gap is not mounted')
  }
  Object.defineProperty(gap, 'getBoundingClientRect', {
    configurable: true,
    value: () => new DOMRect(0, 0, 200, 40),
  })
  Object.defineProperty(scrollRoot, 'getBoundingClientRect', {
    configurable: true,
    value: () => new DOMRect(0, 0, 200, 100),
  })
  act(() => {
    scrollRoot.dispatchEvent(new Event('scroll'))
  })
}

async function waitForState(condition: () => boolean) {
  const deadline = Date.now() + 1000
  while (!condition() && Date.now() < deadline) {
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 10))
    })
  }
  return condition()
}

// Presses a command in a message, then Run, and lets the countdown end.
async function runMessageCommand(commandButton: HTMLButtonElement) {
  await act(async () => userEvent.click(commandButton))
  const framed = await waitForState(
    () => document.querySelector('.command-frame-run') !== null,
  )
  if (!framed) throw new Error('Expected the frame of the command')
  const runButton = requireElement(
    document.querySelector<HTMLButtonElement>('.command-frame-run'),
  )
  // Only the countdown uses intervals from here.
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] })
  await act(async () => userEvent.click(runButton))
  await act(async () => vi.advanceTimersByTimeAsync(3_000))
  vi.useRealTimers()
}

// Opens the first listed pending card.
async function openPendingCards() {
  const lineReady = await waitForState(
    () => container.querySelector('.pending-cards-line') !== null,
  )
  if (!lineReady) throw new Error('Expected the pending cards line')
  await userEvent.click(
    requireElement(
      container.querySelector<HTMLButtonElement>('.pending-cards-line'),
    ),
  )
  // A single card opens without a list.
  const row = container.querySelector<HTMLButtonElement>(
    '.pending-card-row-trigger',
  )
  if (row !== null) await userEvent.click(row)
}

async function waitForMessagePage(
  prerequisiteMet: () => boolean,
  messageId: string,
) {
  const pageLoaded = await waitForState(
    () =>
      prerequisiteMet() &&
      container.querySelector(`[data-message-id="${messageId}"]`) !== null,
  )
  if (!pageLoaded) throw new Error(`Message page did not load: ${messageId}`)
}

function normalizeAsyncActionLineTime(text: string | null | undefined) {
  return text?.replace(/ · \d{2}:\d{2}$/, ' · <time>') ?? null
}

function terminalFeedback() {
  return Array.from(
    container.querySelectorAll('.conversation-terminal-action-status'),
    (element) => element.textContent,
  ).filter((text) => text !== '')
}

function setTextareaValue(textarea: HTMLTextAreaElement, value: string) {
  act(() => {
    const valueSetter = Reflect.getOwnPropertyDescriptor(
      textarea.constructor.prototype,
      'value',
    )?.set
    if (valueSetter !== undefined) {
      Reflect.apply(valueSetter, textarea, [value])
    }
    textarea.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

function expectDraftRetained(
  textarea: HTMLTextAreaElement,
  selector: string,
  expectedValue: string,
) {
  const currentTextarea = container.querySelector<HTMLTextAreaElement>(selector)
  const snapshot = () => ({
    sameTextarea: textarea === currentTextarea,
    value: currentTextarea?.value,
  })
  expect(snapshot()).toEqual({
    sameTextarea: true,
    value: expectedValue,
  })
}

// The own messages of a conversation that is loaded as a whole.
function wholeConversationSource(
  sessionId: string,
  messages: readonly ChatItem[],
): OwnMessageSource {
  const entries = ownEntries([...messages], 0, 0)
  return {
    sessionId,
    head: 0,
    prefix: [],
    latest: entries,
    complete: true,
    gap: null,
    read: () => ({ entries, complete: true, gap: null }),
    load: () => Promise.resolve(null),
    open: () => undefined,
    cancel: () => undefined,
    opening: false,
    linkOpening: false,
    interruptions: { current: 0 },
    setError: () => undefined,
  }
}

function renderView(
  onAction: ActionHandler,
  viewSession: Session = session,
  onSelectSession: (id: string) => void = () => undefined,
  viewMessages: readonly ChatItem[] = [],
  viewActions: SessionActions | null = actions,
  isMobile = false,
  viewBackgroundTasks: readonly BackgroundTask[] = [],
  viewSessions: readonly Session[] = [],
  sessionInfoOpen = false,
  onToggleSessionInfo?: () => void,
  pendingPermissionAction?: PendingPermissionAction | null,
  today: {
    isToday: boolean
    onToggleToday: (isToday: boolean) => void
  } = { isToday: false, onToggleToday: () => undefined },
  onRewind?: (
    messageId: string,
    mode: RewindMode,
    draft: string,
    messageTimestamp?: string,
  ) => Promise<boolean>,
) {
  renderedSessionIds.add(viewSession.id)
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <SessionLinkContextHarness
        sessions={viewSessions}
        onSelectSession={onSelectSession}
      >
        <ConversationPaneView
          session={viewSession}
          sessions={viewSessions}
          messages={viewMessages}
          ownMessageSource={wholeConversationSource(
            viewSession.id,
            viewMessages,
          )}
          backgroundTasks={viewBackgroundTasks}
          actions={viewActions}
          pendingPermissionActions={
            pendingPermissionAction === undefined ||
            pendingPermissionAction === null
              ? {}
              : {
                  [pendingPermissionAction.requestId]: pendingPermissionAction,
                }
          }
          loading={false}
          error={null}
          onAction={onAction}
          {...(onRewind === undefined ? {} : { onRewind })}
          onSelectSession={onSelectSession}
          isMobile={isMobile}
          isToday={today.isToday}
          onToggleToday={today.onToggleToday}
          sessionInfoOpen={sessionInfoOpen}
          {...(onToggleSessionInfo === undefined
            ? {}
            : { onToggleSessionInfo })}
        />
      </SessionLinkContextHarness>,
    )
  })
}

function LinkedMessageMissingNoticeHarness({
  isMobile = false,
}: {
  isMobile?: boolean
}) {
  const [visible, setVisible] = useState(true)
  return (
    <ConversationPaneView
      session={session}
      messages={[]}
      actions={actions}
      loading={false}
      error={null}
      linkedMessageMissing={visible}
      onDismissLinkedMessageMissing={() => {
        setVisible(false)
      }}
      onAction={() => Promise.resolve(true)}
      onSelectSession={() => undefined}
      isMobile={isMobile}
    />
  )
}

it.each([
  { input: 'dismiss', isMobile: false },
  { input: 'wheel', isMobile: false },
  { input: 'touch', isMobile: true },
  { input: 'keyboard', isMobile: false },
])(
  'hides the missing linked message notice on $input input',
  async ({ input, isMobile }) => {
    root ??= createRoot(container)
    act(() => {
      root?.render(<LinkedMessageMissingNoticeHarness isMobile={isMobile} />)
    })

    const snapshot = () => ({
      notice: container.querySelector('.conversation-link-missing-notice')
        ?.textContent,
      composerDisabled:
        container.querySelector<HTMLTextAreaElement>('[aria-label="Message"]')
          ?.disabled ?? null,
    })
    expect(snapshot()).toEqual({
      notice:
        'The linked message is no longer in this sessionShowing the latest messages.',
      composerDisabled: false,
    })

    if (input === 'dismiss') {
      await userEvent.click(
        requireElement(
          container.querySelector<HTMLButtonElement>(
            '.conversation-link-missing-dismiss',
          ),
        ),
      )
    } else if (input === 'wheel') {
      act(() => {
        requireElement(
          container.querySelector<HTMLElement>('.conversation-scroll'),
        ).dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: 24 }))
      })
    } else if (input === 'touch') {
      act(() => {
        requireElement(
          container.querySelector<HTMLElement>('.conversation-scroll'),
        ).dispatchEvent(new Event('touchmove', { bubbles: true }))
      })
    } else {
      act(() => {
        const scroll = requireElement(
          container.querySelector<HTMLElement>('.conversation-scroll'),
        )
        scroll.focus()
        scroll.dispatchEvent(
          new KeyboardEvent('keydown', { bubbles: true, key: 'PageDown' }),
        )
      })
    }

    expect(snapshot()).toEqual({ notice: undefined, composerDisabled: false })
  },
)

it('opens phone message actions on tap and closes them on an outside tap', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    session,
    () => undefined,
    [{ type: 'user', id: 'fixture-message', text: 'A fictional request.' }],
    actions,
    true,
  )
  const message = requireElement(
    container.querySelector<HTMLElement>('.chat-user-group .message-actions'),
  )
  act(() => {
    message.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerType: 'touch',
        button: 0,
      }),
    )
    message.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })
  const menuAfterMessageTap = message.getAttribute('data-menu-open')
  const outside = requireElement(
    container.querySelector('.conversation-header'),
  )
  act(() => {
    outside.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerType: 'touch',
        button: 0,
      }),
    )
  })

  const actual = `${menuAfterMessageTap ?? ''}\n${message.getAttribute('data-menu-open') ?? ''}`
  expect(actual).toEqual('true\n')
})

function renderWorktreePathBranch(
  worktreePath: string | null,
  isMobile = true,
) {
  const branchSession = {
    ...session,
    branch: 'feature/queue-recovery',
    worktreePath,
  }
  if (isMobile) {
    root ??= createRoot(container)
    act(() => {
      root?.render(
        <SessionInfoSheetSummary
          session={branchSession}
          usage={null}
          onSelectSession={() => undefined}
        />,
      )
    })
  } else {
    renderView(vi.fn().mockResolvedValue(true), branchSession)
  }
  return requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-worktree-path-trigger, .session-branch',
    ),
  )
}

function renderLinkedWindowView(
  messages: readonly ChatItem[],
  latestMessages: readonly ChatItem[],
  onBackToLatest: () => void,
  newerMessages: readonly ChatItem[] = [],
) {
  renderedSessionIds.add(session.id)
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <SessionLinkContextHarness
        sessions={[]}
        onSelectSession={() => undefined}
      >
        <ConversationPaneView
          session={session}
          messages={latestMessages}
          start={0}
          latestStart={100}
          linkedWindowMessages={messages}
          linkedWindowStart={0}
          newerMessages={newerMessages}
          newerStart={messages.length}
          linkedWindow
          onBackToLatest={onBackToLatest}
          actions={actions}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
        />
      </SessionLinkContextHarness>,
    )
  })
}

function getCompactingStatusSnapshot() {
  return {
    workingStatus: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    detail:
      container.querySelector('.conversation-status-band-inline-detail')
        ?.textContent ?? null,
    inProgressItems: container.querySelectorAll('.tool-in-progress').length,
  }
}

it.each([
  {
    description: 'a conflicting pull request',
    mergeable: 'CONFLICTING' as const,
    expectedRows: 0,
  },
  {
    description: 'a mergeable pull request',
    mergeable: 'MERGEABLE' as const,
    expectedRows: 1,
  },
  {
    description: 'a pull request with unknown mergeability',
    mergeable: 'UNKNOWN' as const,
    expectedRows: 1,
  },
])(
  'shows $expectedRows merge band rows for $description',
  ({ mergeable, expectedRows }) => {
    const pullRequest = {
      number: 42,
      state: 'Open' as const,
      owner: 'example-org',
      repo: 'example-service',
      title: 'Update service behavior',
      url: 'https://github.com/example-org/example-service/pull/42',
      headSha: 'fixture-head-sha',
      mergeable,
      ciState: 'Successful' as const,
      isCurrentBranch: true,
    }
    renderView(
      () => Promise.resolve(true),
      { ...session, pullRequest, pullRequests: [pullRequest] },
      undefined,
      [],
      actions,
      true,
    )

    const snapshot = () => ({
      mergeRows: container.querySelectorAll('.merge-band-row').length,
      mergeButtons: container.querySelectorAll('.merge-band button').length,
    })
    expect(snapshot()).toEqual({
      mergeRows: expectedRows,
      mergeButtons: expectedRows,
    })
  },
)

it('resumes an ended session and restores the composer after it becomes active', async () => {
  let resolveResume: ((success: boolean) => void) | undefined
  const resumeRequest = new Promise<boolean>((resolve) => {
    resolveResume = resolve
  })
  const calls: string[] = []
  const onAction: ActionHandler = (action) => {
    calls.push(action)
    return resumeRequest
  }
  renderView(onAction, endedSession, () => undefined, [], endedActions)

  const resumeButton = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-ended-resume'),
  )
  await act(async () => {
    await userEvent.click(resumeButton)
  })
  const pending = {
    label: resumeButton.textContent,
    disabled: resumeButton.disabled,
    composerVisible:
      container.querySelector('.conversation-composer textarea') !== null,
    title: container.querySelector('.conversation-ended-title')?.textContent,
    endedAt: container
      .querySelector('.conversation-ended time')
      ?.getAttribute('datetime'),
    hint: container.querySelector('.conversation-ended-hint')?.textContent,
  }

  await act(async () => {
    resolveResume?.(true)
    await resumeRequest
  })
  const afterRequest = {
    label: container.querySelector('.conversation-ended-resume')?.textContent,
    composerVisible:
      container.querySelector('.conversation-composer textarea') !== null,
  }

  renderView(onAction, endedSession, () => undefined, [], actions)
  const afterSessionResumes = {
    endedBannerVisible: container.querySelector('.conversation-ended') !== null,
    composerVisible:
      container.querySelector('.conversation-composer textarea') !== null,
  }

  const getActual = () => ({
    calls,
    pending,
    afterRequest,
    afterSessionResumes,
  })
  const expected = {
    calls: ['resume'],
    pending: {
      label: 'Resuming…',
      disabled: true,
      composerVisible: false,
      title: 'This session has ended',
      endedAt: '2026-01-01T05:32:00.000Z',
      hint: ' · Resume it to keep talking',
    },
    afterRequest: { label: 'Resuming…', composerVisible: false },
    afterSessionResumes: { endedBannerVisible: false, composerVisible: true },
  }
  expect(getActual()).toEqual(expected)
})

it('keeps legacy ended sessions resumable when actions omit resume', () => {
  renderView(
    () => Promise.resolve(true),
    endedSession,
    () => undefined,
    [],
    legacyEndedActions,
  )

  const resumeButton = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-ended-resume'),
  )
  const actual = () => ({
    label: resumeButton.textContent,
    disabled: resumeButton.disabled,
  })
  expect(actual()).toEqual({ label: 'Resume', disabled: false })
})

it('disables Resume when the session has no tmux location', () => {
  renderView(
    () => Promise.resolve(true),
    endedSession,
    () => undefined,
    [],
    { ...endedActions, resume: false },
  )

  const resumeButton = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-ended-resume'),
  )
  const actual = () => ({
    label: resumeButton.textContent,
    disabled: resumeButton.disabled,
    title: resumeButton.title,
    hint: container.querySelector('.conversation-ended-hint')?.textContent,
  })
  expect(actual()).toEqual({
    label: 'Resume',
    disabled: true,
    title: 'This session has no tmux location',
    hint: ' · Resume is unavailable because this session has no tmux location',
  })
})

it('explains why Resume is disabled when the working directory is missing', () => {
  renderView(
    () => Promise.resolve(true),
    endedSession,
    () => undefined,
    [],
    {
      ...endedActions,
      resume: false,
      resumeDisabledReason: 'workingDirectoryMissing',
    },
  )

  const resumeButton = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-ended-resume'),
  )
  const actual = () => ({
    label: resumeButton.textContent,
    disabled: resumeButton.disabled,
    title: resumeButton.title,
    hint: container.querySelector('.conversation-ended-hint')?.textContent,
  })
  expect(actual()).toEqual({
    label: 'Resume',
    disabled: true,
    title: 'This session’s working directory does not exist',
    hint: ' · Resume is unavailable because this session’s working directory does not exist',
  })
})

it.each([
  [
    'no tmux location',
    'noTmux',
    'Resume is unavailable because this session has no tmux location',
  ],
  [
    'a missing working directory',
    'workingDirectoryMissing',
    'Resume is unavailable because this session’s working directory does not exist',
  ],
] as const)(
  'shows the disabled reason on mobile with %s',
  (_condition, reason, hint) => {
    renderView(
      () => Promise.resolve(true),
      endedSession,
      () => undefined,
      [],
      { ...endedActions, resume: false, resumeDisabledReason: reason },
      true,
    )

    const resumeButton = requireElement(
      container.querySelector<HTMLButtonElement>('.conversation-ended-resume'),
    )
    const actual = () => ({
      mobile: container
        .querySelector('.conversation-pane')
        ?.getAttribute('data-mobile'),
      label: resumeButton.textContent,
      disabled: resumeButton.disabled,
      hint: container.querySelector('.conversation-ended-hint')?.textContent,
    })
    expect(actual()).toEqual({
      mobile: 'true',
      label: 'Resume session',
      disabled: true,
      hint: ` · ${hint}`,
    })
  },
)

type SettleResumeRequest = (
  resolve: (success: boolean) => void,
  reject: (reason: Error) => void,
) => void

const resumeFailureCases: [string, SettleResumeRequest][] = [
  [
    'a false result',
    (resolve) => {
      resolve(false)
    },
  ],
  [
    'a rejected request',
    (_resolve, reject) => {
      reject(new Error('fixture error'))
    },
  ],
]

it.each(resumeFailureCases)(
  're-enables Resume after %s',
  async (_name, settleRequest) => {
    let resolveResume: ((success: boolean) => void) | undefined
    let rejectResume: ((reason: Error) => void) | undefined
    const resumeRequest = new Promise<boolean>((resolve, reject) => {
      resolveResume = resolve
      rejectResume = reject
    })
    const calls: string[] = []
    const onAction: ActionHandler = (action) => {
      calls.push(action)
      return resumeRequest
    }
    renderView(onAction, endedSession, () => undefined, [], endedActions)

    const resumeButton = requireElement(
      container.querySelector<HTMLButtonElement>('.conversation-ended-resume'),
    )
    await act(async () => {
      await userEvent.click(resumeButton)
    })
    await act(async () => {
      if (resolveResume === undefined || rejectResume === undefined) {
        throw new Error('Resume request was not initialized')
      }
      settleRequest(resolveResume, rejectResume)
      await resumeRequest.catch(() => undefined)
    })

    const actual = () => ({
      calls,
      label: resumeButton.textContent,
      disabled: resumeButton.disabled,
    })
    expect(actual()).toEqual({
      calls: ['resume'],
      label: 'Resume',
      disabled: false,
    })
  },
)

it('allows retrying when a successful request does not start the session', async () => {
  vi.useFakeTimers()
  const calls: string[] = []
  const onAction: ActionHandler = (action) => {
    calls.push(action)
    return Promise.resolve(true)
  }
  renderView(onAction, endedSession, () => undefined, [], endedActions)

  const resumeButton = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-ended-resume'),
  )
  await act(async () => {
    resumeButton.click()
    await Promise.resolve()
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(35_000)
  })
  await act(async () => {
    resumeButton.click()
    await Promise.resolve()
  })

  const actual = () => ({
    calls,
    label: resumeButton.textContent,
    disabled: resumeButton.disabled,
  })
  expect(actual()).toEqual({
    calls: ['resume', 'resume'],
    label: 'Resuming…',
    disabled: true,
  })
})

function SessionLinkContextHarness({
  children,
  sessions,
  onSelectSession,
}: {
  children: ReactNode
  sessions: readonly Session[]
  onSelectSession: (id: string) => void
}) {
  const sessionLinkTargets = useSessionLinkTargets(sessions)
  return (
    <MarkdownSessionLinksProvider
      sessions={sessionLinkTargets}
      onSelectSession={onSelectSession}
    >
      {children}
    </MarkdownSessionLinksProvider>
  )
}

function renderConversationMessages(
  messages: readonly ChatItem[],
  start: number,
  isMobile = false,
  loadingOlder = false,
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <ConversationPaneView
        session={session}
        messages={messages}
        start={start}
        actions={actions}
        loading={false}
        loadingOlder={loadingOlder}
        error={null}
        onAction={() => Promise.resolve(true)}
        onSelectSession={() => undefined}
        isMobile={isMobile}
      />,
    )
  })
}

function treeSession(
  id: string,
  title: string,
  parent: Session | null = null,
): Session {
  return {
    ...session,
    id,
    title,
    hasSessionTree: true,
    ancestorSessionIds:
      parent === null ? [] : [...parent.ancestorSessionIds, parent.id],
    parent: parent === null ? null : { id: parent.id, title: parent.title },
  }
}

function treeNode(
  id: string,
  parentId: string | null,
  title: string,
): SessionTreeNode {
  return {
    id,
    parentId,
    category: 'in_progress',
    isActive: true,
    kind: null,
    title,
    preview: null,
    elapsedSeconds: 0,
    task: null,
    repo: session.repo,
    vibeMode: { mode: 'disabled' },
    pullRequest: null,
  }
}

function inboxFetch(respondToTreeRequest: (url: string) => Promise<Response>) {
  return vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/tree')) return respondToTreeRequest(url)
    return Promise.resolve(jsonResponse({}))
  })
}

function renderInboxPanes(
  sessions: readonly Session[],
  selectedSession: Session,
  sessionRefreshRevisions: ReadonlyMap<string, number> = new Map(),
) {
  root ??= createRoot(container)
  const inboxProps = {
    sessions,
    selectedId: selectedSession.id,
    loaded: true,
    error: null,
    connectionError: null,
    lastUpdatedAt: 0,
    onSelect: () => undefined,
    laterExpanded: false,
    onToggleLater: () => undefined,
    onToggleToday: () => undefined,
    doneExpanded: false,
    onToggleDone: () => undefined,
  }
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <InboxConversationPanes
          inboxProps={inboxProps}
          sessions={sessions}
          selectedSession={selectedSession}
          sessionRefreshRevisions={sessionRefreshRevisions}
          isMobile={false}
          showMobileConversation={false}
          sessionInfoOpen
          onBack={() => undefined}
          onLater={() => undefined}
          onCloseSession={() => undefined}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
}

it('refreshes a session tree only when a tree member changes', async () => {
  const rootSession = treeSession('root-session', 'Root session')
  const childSession = treeSession(
    'child-session',
    'Child session',
    rootSession,
  )
  const unrelatedSession = treeSession('unrelated-session', 'Other session')
  const sessions = [rootSession, childSession, unrelatedSession]
  const addedSession = treeSession(
    'added-session',
    'Added session',
    rootSession,
  )
  const tree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
  ]
  let treeRequestCount = 0
  const fetcher = inboxFetch(() => {
    treeRequestCount += 1
    return Promise.resolve(
      jsonResponse({
        revision: treeRequestCount,
        sessions:
          treeRequestCount === 1
            ? tree
            : [
                ...tree,
                treeNode(addedSession.id, rootSession.id, addedSession.title),
              ],
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes(
    sessions,
    rootSession,
    new Map([
      [rootSession.id, 1],
      [childSession.id, 1],
    ]),
  )
  await waitForState(
    () => container.querySelector('#session-tree-row-child-session') !== null,
  )

  renderInboxPanes(
    sessions,
    rootSession,
    new Map([
      [rootSession.id, 1],
      [childSession.id, 1],
      [unrelatedSession.id, 2],
    ]),
  )
  const requestsAfterUnrelatedChange = fetcher.mock.calls.map(([input]) =>
    requestUrl(input),
  )

  renderInboxPanes(
    [...sessions, addedSession],
    rootSession,
    new Map([
      [rootSession.id, 1],
      [childSession.id, 1],
      [unrelatedSession.id, 2],
      [addedSession.id, 3],
    ]),
  )
  await waitForState(
    () =>
      fetcher.mock.calls.some(([input]) =>
        requestUrl(input).endsWith('/tree'),
      ) &&
      fetcher.mock.calls.filter(([input]) =>
        requestUrl(input).endsWith('/tree'),
      ).length === 2,
  )
  await waitForState(
    () => container.querySelector('#session-tree-row-added-session') !== null,
  )

  const snapshot = () => ({
    requestsAfterUnrelatedChange,
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    addedChildRow:
      container.querySelector('#session-tree-row-added-session') !== null,
  })
  expect(snapshot()).toEqual({
    requestsAfterUnrelatedChange: [
      '/api/sessions/root-session/tree',
      '/api/sessions/root-session/messages?limit=100',
      '/api/sessions/root-session/actions',
    ],
    requests: [
      '/api/sessions/root-session/tree',
      '/api/sessions/root-session/messages?limit=100',
      '/api/sessions/root-session/actions',
      '/api/sessions/root-session/tree',
    ],
    addedChildRow: true,
  })
})

it('uses existing descendant revisions for the initial tree request', async () => {
  const rootSession = treeSession('root-session', 'Root session')
  const childSession = treeSession(
    'child-session',
    'Child session',
    rootSession,
  )
  const sessions = [rootSession, childSession]
  const tree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
  ]
  const fetcher = inboxFetch(() =>
    Promise.resolve(jsonResponse({ revision: 1, sessions: tree })),
  )
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes(
    sessions,
    rootSession,
    new Map([
      [rootSession.id, 1],
      [childSession.id, 2],
    ]),
  )
  await waitForState(
    () => container.querySelector('#session-tree-row-child-session') !== null,
  )

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    childRow:
      container.querySelector('#session-tree-row-child-session') !== null,
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/root-session/tree',
      '/api/sessions/root-session/messages?limit=100',
      '/api/sessions/root-session/actions',
    ],
    childRow: true,
  })
})

it('refetches the initial tree when a member changes while it loads', async () => {
  const rootSession = treeSession('root-session', 'Root session')
  const childSession = treeSession(
    'child-session',
    'Child session',
    rootSession,
  )
  const sessions = [rootSession, childSession]
  const tree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
  ]
  let resolveInitialTree: ((response: Response) => void) | undefined
  const initialTreeResponse = new Promise<Response>((resolve) => {
    resolveInitialTree = resolve
  })
  let treeRequestCount = 0
  const fetcher = inboxFetch(() => {
    treeRequestCount += 1
    return treeRequestCount === 1
      ? initialTreeResponse
      : Promise.resolve(jsonResponse({ revision: 2, sessions: tree }))
  })
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes(
    sessions,
    rootSession,
    new Map([
      [rootSession.id, 1],
      [childSession.id, 1],
    ]),
  )
  await waitForState(() => treeRequestCount === 1)

  renderInboxPanes(
    sessions,
    rootSession,
    new Map([
      [rootSession.id, 1],
      [childSession.id, 2],
    ]),
  )
  const requestsWhileInitialTreeIsPending = treeRequestCount

  await act(async () => {
    resolveInitialTree?.(jsonResponse({ revision: 1, sessions: tree }))
    await initialTreeResponse
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(() => treeRequestCount === 2)
  await waitForState(
    () => container.querySelector('#session-tree-row-child-session') !== null,
  )

  const snapshot = () => ({
    requestsWhileInitialTreeIsPending,
    treeRequestCount,
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
  })
  expect(snapshot()).toEqual({
    requestsWhileInitialTreeIsPending: 1,
    treeRequestCount: 2,
    requests: [
      '/api/sessions/root-session/tree',
      '/api/sessions/root-session/messages?limit=100',
      '/api/sessions/root-session/actions',
      '/api/sessions/root-session/tree',
    ],
  })
})

async function openMobileActionsMenu() {
  const trigger = requireElement(
    container.querySelector<HTMLButtonElement>(
      'button[aria-label="More actions"]',
    ),
  )
  await act(async () => {
    trigger.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
}

function mobileActionMenuItem(label: string) {
  return requireElement(
    Array.from(
      document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'),
    ).find((item) => item.textContent === label) ?? null,
  )
}

function mobileCopyStatus() {
  const status = container.querySelector<HTMLElement>(
    '.mobile-conversation-copy-status[role="status"]',
  )
  return status === null
    ? null
    : {
        text: status.textContent,
        hidden: status.classList.contains('sr-only'),
      }
}

it('toggles Starred from the mobile actions menu', async () => {
  const onToggleToday = vi.fn()
  renderView(
    () => Promise.resolve(true),
    session,
    undefined,
    [],
    actions,
    true,
    [],
    [],
    false,
    undefined,
    null,
    { isToday: false, onToggleToday },
  )

  await openMobileActionsMenu()
  const toggle = mobileActionMenuItem('Add to Starred')
  await act(async () => {
    toggle.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const snapshot = () => ({
    menuItem: toggle.textContent,
    calls: onToggleToday.mock.calls,
    menuClosed:
      container
        .querySelector('button[aria-label="More actions"]')
        ?.getAttribute('aria-expanded') === 'false',
  })
  expect(snapshot()).toEqual({
    menuItem: 'Add to Starred',
    calls: [[true]],
    menuClosed: true,
  })
})

it('labels a Starred mobile session for removal', async () => {
  const onToggleToday = vi.fn()
  renderView(
    () => Promise.resolve(true),
    session,
    undefined,
    [],
    actions,
    true,
    [],
    [],
    false,
    undefined,
    null,
    { isToday: true, onToggleToday },
  )

  await openMobileActionsMenu()

  const snapshot = () => ({
    menuItem: mobileActionMenuItem('Remove from Starred').textContent,
    calls: onToggleToday.mock.calls,
    starBeforeTitle:
      container.querySelector('.mobile-conversation-starred') !== null,
  })
  expect(snapshot()).toEqual({
    menuItem: 'Remove from Starred',
    calls: [],
    starBeforeTitle: true,
  })
})

it('places the session ID copy action in the mobile menu', async () => {
  renderView(() => Promise.resolve(true), session, undefined, [], actions, true)

  const titleRow = container.querySelector(
    '.mobile-conversation-title .session-heading-title-row',
  )
  await openMobileActionsMenu()
  const copyMenuItem = mobileActionMenuItem('Copy session ID')

  const snapshot = () => ({
    title: titleRow?.querySelector('h1')?.textContent,
    copyAction: copyMenuItem.textContent,
    copyControlBesideTitle:
      titleRow?.querySelector('.conversation-copy-session-id') !== null,
  })

  expect(snapshot()).toEqual({
    title: 'Choose a retry policy',
    copyAction: 'Copy session ID',
    copyControlBesideTitle: false,
  })
})

it.each([
  { description: 'desktop', pinned: false },
  { description: 'a pinned column', pinned: true },
])(
  'opens the Tasks section from the header count on $description',
  async ({ pinned }) => {
    if (pinned) {
      const { innerWidth, innerHeight } = window
      await page.viewport(1280, 800)
      window.localStorage.setItem('agent-watch:session-info-pinned', 'true')
      onTestFinished(async () => {
        window.localStorage.removeItem('agent-watch:session-info-pinned')
        await page.viewport(innerWidth, innerHeight)
      })
    }
    const primaryTask: SessionTask = {
      id: 'fixture-primary-task',
      number: 2048,
      title: 'Improve request reliability',
      priority: 1,
    }
    const secondaryTask: SessionTask = {
      id: 'fixture-secondary-task',
      number: 2046,
      title: 'Add request tracing',
      priority: 4,
    }
    const backgroundTask: BackgroundTask = {
      id: 'fixture-background-task',
      description: 'Review request reliability',
      elapsedSeconds: 12,
      kind: 'subagent',
    }
    const sessionWithLinkedTasks: Session = {
      ...session,
      task: primaryTask,
      tasks: [primaryTask, secondaryTask],
      pullRequest: {
        number: 42,
        state: 'Open',
        owner: 'example-org',
        repo: 'example-project',
        ciState: 'Successful',
        headSha: 'fixture-head-sha',
        isCurrentBranch: true,
      },
    }
    vi.stubGlobal(
      'fetch',
      vi.fn<typeof fetch>((input) => {
        const url = requestUrl(input)
        if (url.endsWith('/messages?limit=100')) {
          return Promise.resolve(
            jsonResponse(messagesResponse([], [backgroundTask])),
          )
        }
        if (url.endsWith('/actions')) {
          return Promise.resolve(jsonResponse(actions))
        }
        return Promise.resolve(jsonResponse({}))
      }),
    )
    function TaskPanelHarness() {
      const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
      return (
        <ConversationPane
          session={sessionWithLinkedTasks}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
          sessionInfoOpen={sessionInfoOpen}
          onToggleSessionInfo={() => {
            setSessionInfoOpen((open) => !open)
          }}
          onCloseSessionInfo={() => {
            setSessionInfoOpen(false)
          }}
        />
      )
    }

    // The rows above Tasks must be in place by the time it is scrolled to.
    const scrolls: { section: string; pullRequestRows: number }[] = []
    vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(function (
      this: Element,
    ) {
      if (!this.classList.contains('session-info-section')) return
      scrolls.push({
        section: this.querySelector('h2')?.textContent.trim() ?? '',
        pullRequestRows: container.querySelectorAll('.session-pr-rows li')
          .length,
      })
    })
    root = createRoot(container)
    act(() => root?.render(<TaskPanelHarness />))
    const headerCount = await waitForState(
      () =>
        container.querySelector<HTMLButtonElement>('.session-task-links') !==
        null,
    )
    if (!headerCount) throw new Error('Expected the linked-task count')
    await act(async () => {
      for (let index = 0; index < 12; index += 1) await Promise.resolve()
    })
    await act(async () => {
      requireElement(
        container.querySelector<HTMLButtonElement>('.session-task-links'),
      ).click()
      await Promise.resolve()
    })

    const snapshot = () => ({
      count: container.querySelector('.session-task-links')?.textContent,
      sections: sessionInfoHeadings(),
      taskCount: container.querySelectorAll('.session-tasks-panel-list li')
        .length,
      headerPopover: document.body.querySelector('.session-task-links-menu'),
      docked:
        container.querySelector('.session-info-overlay[data-docked]') !== null,
      scrolls,
    })
    expect(snapshot()).toEqual({
      count: '+1',
      sections: ['Pull requests 1', 'Running 1', 'Tasks 2'],
      taskCount: 2,
      headerPopover: null,
      docked: pinned,
      scrolls: [{ section: 'Tasks 2', pullRequestRows: 1 }],
    })
  },
)

function sessionInfoHeadings() {
  return Array.from(
    container.querySelectorAll('.session-info-section h2'),
    (heading) => heading.textContent.trim(),
  )
}

function dispatchKey(
  target: EventTarget,
  key: string,
  options: KeyboardEventInit = {},
) {
  const event = new KeyboardEvent('keydown', {
    key,
    bubbles: true,
    cancelable: true,
    ...options,
  })
  target.dispatchEvent(event)
  return event
}

function dispatchKeyInAct(
  target: EventTarget,
  key: string,
  options: KeyboardEventInit = {},
) {
  const event = new KeyboardEvent('keydown', {
    key,
    bubbles: true,
    cancelable: true,
    ...options,
  })
  act(() => {
    target.dispatchEvent(event)
  })
  return event
}

function mockConversationMessageBounds(
  scrollContainer: HTMLElement,
  messages: readonly HTMLElement[],
  bounds: readonly { top: number; height: number }[],
) {
  vi.spyOn(scrollContainer, 'getBoundingClientRect').mockReturnValue(
    DOMRect.fromRect({ x: 0, y: 100, width: 400, height: 300 }),
  )
  vi.spyOn(scrollContainer, 'clientHeight', 'get').mockReturnValue(300)
  messages.forEach((message, index) => {
    const position = bounds[index]
    if (position === undefined) return
    vi.spyOn(message, 'getBoundingClientRect').mockReturnValue(
      DOMRect.fromRect({
        x: 0,
        y: position.top,
        width: 300,
        height: position.height,
      }),
    )
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('EventSource', FakeTranscriptEventSource)
  optimizeImageAttachmentMock.mockReset()
  optimizeImageAttachmentMock.mockImplementation((file) =>
    Promise.resolve(file),
  )
  window.localStorage.clear()
  container = document.createElement('div')
  document.body.append(container)
})

it('opens the pending card that a link leads to', async () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 2,
    title: 'Check the sample result',
    detail: 'Open the sample result and review it.',
    completed: false,
    resolution: null,
    comment: null,
  }
  const cards: PendingCard[] = [
    {
      sessionId: session.id,
      sessionTitle: session.title,
      own: true,
      item: { ...proposal, createdAt: '2026-01-01T00:00:00Z' },
    },
    {
      sessionId: session.id,
      sessionTitle: session.title,
      own: true,
      item: { ...todo, createdAt: '2026-01-01T00:01:00Z' },
    },
  ]
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([proposal, todo], [], {
            start: 0,
            total: 2,
            pendingDescendantCards: cards,
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  const onConsumed = vi.fn()
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        linkedMessage={{ id: 'todo-2', onConsumed }}
        onSelectSession={() => undefined}
      />,
    )
  })
  const expandedTitle = () =>
    container.querySelector('.pending-card-item-heading > strong')?.textContent

  await waitForState(() => expandedTitle() === 'Check the sample result')

  const snapshot = () => ({
    expanded: expandedTitle(),
    consumed: onConsumed.mock.calls.length > 0,
    missingNotice: container.querySelector('[data-linked-message-missing]'),
  })
  expect(snapshot()).toEqual({
    expanded: 'Check the sample result',
    consumed: true,
    missingNotice: null,
  })
})

it('updates the state of a card link once the card stops waiting', async () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 2,
    title: 'Check the sample result',
    detail: 'Open the sample result and review it.',
    completed: false,
    resolution: null,
    comment: null,
  }
  const message: ChatItem = { type: 'assistant', text: 'I added todo-2.' }
  let done = false
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url === '/api/references') {
      const card = {
        reference: `${session.id}/todo-2`,
        title: todo.title,
        state: done ? 'done' : 'waiting',
      }
      return Promise.resolve(
        jsonResponse({ cards: { found: [card], failed: [] } }),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([message], [], {
            start: 0,
            total: 1,
            // The server leaves an empty list out.
            ...(done
              ? {}
              : {
                  pendingDescendantCards: [
                    {
                      sessionId: session.id,
                      sessionTitle: session.title,
                      own: true,
                      item: { ...todo, createdAt: '2026-01-01T00:00:00Z' },
                    },
                  ],
                }),
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  const items = createReferencedItemStores()
  const render = (refreshKey: number) => {
    act(() => {
      root?.render(
        <ReferencedItemsContext.Provider value={items}>
          <ConversationPane
            session={session}
            refreshKey={refreshKey}
            sessionTreeRefreshKey={0}
            onSelectSession={() => undefined}
          />
        </ReferencedItemsContext.Provider>,
      )
    })
  }
  const linkState = () =>
    container
      .querySelector('.chat-assistant-message .reference-link svg')
      ?.getAttribute('aria-label')
  root = createRoot(container)
  render(0)
  await waitForState(() => linkState() === 'Waiting for you')
  const before = linkState()

  done = true
  render(1)
  await waitForState(() => linkState() === 'Done')

  const snapshot = () => ({ before, after: linkState() })
  expect(snapshot()).toEqual({ before: 'Waiting for you', after: 'Done' })
})

it('goes from a card link to the pending card, or else to its message', async () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 2,
    title: 'Check the sample result',
    detail: 'Open the sample result and review it.',
    completed: false,
    resolution: null,
    comment: null,
  }
  const message: ChatItem = {
    type: 'assistant',
    text: 'I added todo-2 after todo-1.',
  }
  const cards: PendingCard[] = [
    {
      sessionId: session.id,
      sessionTitle: session.title,
      own: true,
      item: { ...proposal, createdAt: '2026-01-01T00:00:00Z' },
    },
    {
      sessionId: session.id,
      sessionTitle: session.title,
      own: true,
      item: { ...todo, createdAt: '2026-01-01T00:01:00Z' },
    },
  ]
  const references = [
    {
      reference: `${session.id}/todo-1`,
      title: 'Check the sample page',
      state: 'done',
    },
    {
      reference: `${session.id}/todo-2`,
      title: todo.title,
      state: 'waiting',
    },
  ]
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url === '/api/references') {
      return Promise.resolve(
        jsonResponse({ cards: { found: references, failed: [] } }),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([message], [], {
            start: 0,
            total: 1,
            pendingDescendantCards: cards,
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  const onSelectMessage =
    vi.fn<(sessionId: string, messageId: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <ReferencedItemsContext.Provider value={createReferencedItemStores()}>
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
          onSelectMessage={onSelectMessage}
        />
      </ReferencedItemsContext.Provider>,
    )
  })
  const link = (id: string) =>
    container.querySelector<HTMLAnchorElement>(
      `.chat-assistant-message a[href="?session=${session.id}&message=${id}"]`,
    )
  const linkState = (id: string) =>
    link(id)?.querySelector('svg')?.getAttribute('aria-label')
  const expandedTitle = () =>
    container.querySelector('.pending-card-item-heading > strong')?.textContent
  await waitForState(
    () =>
      linkState('todo-1') === 'Done' &&
      linkState('todo-2') === 'Waiting for you',
  )

  act(() => {
    link('todo-2')?.click()
  })
  await waitForState(() => expandedTitle() === todo.title)
  act(() => {
    link('todo-1')?.click()
  })

  const snapshot = () => ({
    expanded: expandedTitle(),
    selectedMessages: onSelectMessage.mock.calls,
  })
  expect(snapshot()).toEqual({
    expanded: 'Check the sample result',
    selectedMessages: [[session.id, 'todo-1']],
  })
})

it('highlights a linked card that was still waiting when the conversation was cached', async () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 2,
    title: 'Check the sample result',
    detail: null,
    completed: false,
    resolution: null,
    comment: null,
  }
  let done = false
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(
            [
              done
                ? { ...todo, completed: true, resolution: 'completed' }
                : todo,
            ],
            [],
            {
              start: 0,
              total: 1,
              ...(done
                ? {}
                : {
                    pendingDescendantCards: [
                      {
                        sessionId: session.id,
                        sessionTitle: session.title,
                        own: true,
                        item: { ...todo, createdAt: '2026-01-01T00:00:00Z' },
                      },
                    ],
                  }),
            },
          ),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  const onConsumed = vi.fn<() => void>()
  const render = (
    paneKey: string,
    linkedMessage: { id: string; onConsumed: () => void } | null,
  ) => {
    act(() => {
      root?.render(
        <SessionConversationCacheProvider>
          <ConversationPane
            key={paneKey}
            session={session}
            refreshKey={0}
            sessionTreeRefreshKey={0}
            linkedMessage={linkedMessage}
            onSelectSession={() => undefined}
          />
        </SessionConversationCacheProvider>,
      )
    })
  }
  root = createRoot(container)
  render('first', null)
  await waitForState(
    () => container.querySelector('.pending-cards-line') !== null,
  )

  done = true
  render('second', { id: 'todo-2', onConsumed })
  const highlighted = () =>
    Array.from(
      container.querySelectorAll('[data-conversation-message-highlighted]'),
      (element) => element.getAttribute('data-conversation-card-id'),
    )
  await waitForState(() => highlighted().length > 0)

  const snapshot = () => ({
    highlighted: highlighted(),
    consumedCalls: onConsumed.mock.calls,
  })
  expect(snapshot()).toEqual({
    highlighted: [JSON.stringify([session.id, 'todo', 2])],
    consumedCalls: [[]],
  })
})

it('highlights a linked card that only the lookup around it returns', async () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 2,
    title: 'Check the sample result',
    detail: null,
    completed: true,
    resolution: 'completed',
    comment: null,
  }
  const message: ChatItem = { type: 'assistant', text: 'A later message.' }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?around=todo-2')) {
      return Promise.resolve(
        jsonResponse(messagesResponse([todo], [], { start: 0, total: 2 })),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(messagesResponse([message], [], { start: 1, total: 2 })),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        linkedMessage={{ id: 'todo-2', onConsumed: () => undefined }}
        onSelectSession={() => undefined}
      />,
    )
  })
  const highlighted = () =>
    Array.from(
      container.querySelectorAll('[data-conversation-message-highlighted]'),
      (element) => element.getAttribute('data-conversation-card-id'),
    )
  await waitForState(() => highlighted().length > 0)

  const snapshot = () => ({
    highlighted: highlighted(),
    missingNotice: container.querySelector('[data-linked-message-missing]'),
  })
  expect(snapshot()).toEqual({
    highlighted: [JSON.stringify([session.id, 'todo', 2])],
    missingNotice: null,
  })
})

it('provides session links to cards through the conversation pane context', async () => {
  const linkedSession: Session = {
    ...session,
    id: '11111111-1111-4111-8111-111111111111',
    category: 'done',
    title: 'Linked session',
  }
  const todo: ChatItem = {
    type: 'todo',
    seq: 1,
    title: 'Review the session',
    detail: `Open ${linkedSession.id} for context.`,
    completed: false,
    resolution: null,
    comment: null,
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([todo])))
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  const onSelectSession = vi.fn<(id: string) => void>()
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        sessions={[linkedSession]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={onSelectSession}
      />,
    )
  })

  await waitForState(
    () => container.querySelector('.chat-todo-detail a') !== null,
  )
  const link = requireElement(
    container.querySelector<HTMLAnchorElement>('.chat-todo-detail a'),
  )
  act(() => {
    link.click()
  })

  const getActual = () => ({
    href: link.getAttribute('href'),
    selectedSessions: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual({
    href: `?session=${linkedSession.id}&screen=conversation`,
    selectedSessions: [linkedSession.id],
  })
})

it('opens a sheet when a phone reader taps a session in the conversation', async () => {
  const linkedSession: Session = {
    ...session,
    id: '11111111-1111-4111-8111-111111111111',
    title: 'Linked session',
  }
  const reply: ChatItem = {
    type: 'assistant',
    text: `See ${linkedSession.id} for context.`,
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([reply])))
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  const onSelectSession = vi.fn<(id: string) => void>()
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        isMobile
        session={session}
        sessions={[linkedSession]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={onSelectSession}
      />,
    )
  })

  await waitForState(() => container.querySelector('a.reference-link') !== null)
  const link = requireElement(
    container.querySelector<HTMLAnchorElement>('a.reference-link'),
  )
  act(() => {
    link.click()
  })

  const getActual = () => ({
    sheet:
      document.querySelector('.reference-sheet')?.getAttribute('aria-label') ??
      null,
    selectedSessions: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual({ sheet: 'Reference', selectedSessions: [] })
})

it('keeps session IDs as written in a draft under review', async () => {
  const linkedSession: Session = {
    ...session,
    id: '11111111-1111-4111-8111-111111111111',
    title: 'Linked session',
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/review-documents')) {
      return Promise.resolve(
        jsonResponse([
          {
            id: 'fixture-linked-draft',
            kind: 'issue_comment',
            target: {
              repository: 'example/web-app',
              issueNumber: 412,
              title: 'Delivery checks fail on the fourth attempt',
            },
            canSave: true,
            canFinish: true,
          },
        ]),
      )
    }
    if (url.endsWith('/review-documents/fixture-linked-draft')) {
      return Promise.resolve(
        jsonResponse({
          id: 'fixture-linked-draft',
          revision: 'fixture-linked-revision',
          frontmatter: { priority: 'normal' },
          body: `Follow up in ${linkedSession.id}.`,
        }),
      )
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function ReviewHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <ConversationPane
        session={{
          ...session,
          kind: 'Review',
          reviewDocumentIds: ['fixture-linked-draft'],
          webUis: [],
        }}
        sessions={[linkedSession]}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={() => {
          setSessionInfoOpen((open) => !open)
        }}
        onCloseSessionInfo={() => {
          setSessionInfoOpen(false)
        }}
      />
    )
  }

  const linkText = (selector: string) =>
    container.querySelector(`${selector} a.reference-link`)?.textContent ?? null
  const clickButton = async (selector: string) => {
    await waitForState(() => container.querySelector(selector) !== null)
    await act(async () => {
      await userEvent.click(
        requireElement(container.querySelector<HTMLButtonElement>(selector)),
      )
    })
  }

  container.style.height = '100dvh'
  root = createRoot(container)
  act(() => root?.render(<ReviewHarness />))
  await clickButton('.conversation-status-band-review')
  await waitForState(
    () => linkText('.review-document-issue-comment-body') !== null,
  )

  expect(linkText('.review-document-issue-comment-body')).toEqual(
    linkedSession.id,
  )
})

it('posts a message when randomUUID is unavailable', async () => {
  const messagesRequestPaths: string[] = []
  vi.stubGlobal('crypto', {
    getRandomValues: (bytes: Uint8Array) => bytes.fill(0),
  })
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      messagesRequestPaths.push(url)
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/messages?from=0')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    if (url.endsWith('/messages') && init?.method === 'POST') {
      return Promise.resolve(
        jsonResponse({
          queuedPromptId: '00000000-0000-4000-8000-000000000000',
        }),
      )
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })

  const composerReady = await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>('textarea')?.disabled ===
      false,
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Send without randomUUID')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  const requestWasSent = await waitForState(() =>
    fetcher.mock.calls.some(
      ([input, init]) =>
        requestUrl(input).endsWith('/messages') && init?.method === 'POST',
    ),
  )
  const confirmationRequestWasSent = await waitForState(() =>
    messagesRequestPaths.some((url) => url.includes('pendingPromptIds=')),
  )
  const getRequestPaths = messagesRequestPaths.slice()
  const postRequest = fetcher.mock.calls
    .filter(
      ([input, init]) =>
        requestUrl(input).endsWith('/messages') && init?.method === 'POST',
    )
    .map(([input, init]) => ({
      url: requestUrl(input),
      body: typeof init?.body === 'string' ? init.body : null,
    }))
  const snapshot = () => ({
    composerReady,
    requestWasSent,
    confirmationRequestWasSent,
    getRequestPaths,
    postRequest,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    composerReady: true,
    requestWasSent: true,
    confirmationRequestWasSent: true,
    getRequestPaths: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?from=0&pendingPromptIds=00000000-0000-4000-8000-000000000000',
    ],
    postRequest: [
      {
        url: '/api/sessions/sample-session/messages',
        body: JSON.stringify({
          content: 'Send without randomUUID',
          messageId: '00000000-0000-4000-8000-000000000000',
        }),
      },
    ],
    alert: null,
  })
})

it('shows the normal latest conversation when a replacement linked lookup fails', async () => {
  const firstMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-first-linked-message',
    text: 'The first linked message.',
  }
  const tailMessages = Array.from({ length: 100 }, (_, index) => ({
    type: 'assistant' as const,
    id: `fixture-window-tail-${String(index)}`,
    text: `Tail message ${String(index)}.`,
  }))
  let setSecondLink: (() => void) | undefined
  let clearSecondLink: (() => void) | undefined
  let reopenSecondLink: (() => void) | undefined
  let refreshLatestAgain: (() => void) | undefined
  const latestRefreshRequests: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('stableDigest=fixture-latest-digest')) {
      latestRefreshRequests.push(url)
    }
    if (
      url.endsWith('/messages?limit=100') ||
      url.includes('stableDigest=fixture-latest-digest')
    ) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(tailMessages, [], {
            start: 20,
            total: 120,
            epoch: 'fixture-window-epoch',
            stableStart: 20,
            stableEnd: 120,
            stableDigest: 'fixture-latest-digest',
          }),
        ),
      )
    }
    if (
      url ===
      '/api/sessions/sample-session/messages?around=fixture-first-linked-message'
    ) {
      return Promise.resolve(
        jsonResponse({
          messages: [firstMessage],
          backgroundTasks: [],
          start: 0,
          total: 120,
          hasUnansweredProposal: false,
          activeQuestionIndex: null,
          epoch: 'fixture-window-epoch',
        }),
      )
    }
    if (
      url ===
      '/api/sessions/sample-session/messages?from=20&limit=100&epoch=fixture-window-epoch'
    ) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(tailMessages, [], {
            start: 20,
            total: 120,
            epoch: 'fixture-window-epoch',
          }),
        ),
      )
    }
    if (
      url ===
      '/api/sessions/sample-session/messages?around=fixture-second-linked-message'
    ) {
      return Promise.resolve(
        jsonResponse({ error: 'Temporary message lookup failure.' }, 503),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function LinkedLookupHarness() {
    const [linkedMessageId, setLinkedMessageId] = useState<string | null>(
      'fixture-first-linked-message',
    )
    const [refreshKey, setRefreshKey] = useState(0)
    setSecondLink = () => {
      setLinkedMessageId('fixture-second-linked-message')
      setRefreshKey(1)
    }
    clearSecondLink = () => {
      setLinkedMessageId(null)
      setRefreshKey(3)
    }
    reopenSecondLink = () => {
      setLinkedMessageId('fixture-second-linked-message')
      setRefreshKey(4)
    }
    refreshLatestAgain = () => {
      setRefreshKey(2)
    }
    return (
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        linkedMessage={
          linkedMessageId === null
            ? null
            : { id: linkedMessageId, onConsumed: () => {} }
        }
        onSelectSession={() => {}}
      />
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <LinkedLookupHarness />
      </SessionOperationProvider>,
    )
  })
  await waitForState(
    () =>
      isLinkedWindowOpen() &&
      container.querySelector('[data-message-id="fixture-window-tail-0"]') !==
        null,
  )
  act(() => {
    setSecondLink?.()
  })
  await waitForState(() =>
    fetcher.mock.calls.some(([input]) =>
      requestUrl(input).endsWith(
        '/messages?around=fixture-second-linked-message',
      ),
    ),
  )
  await waitForState(
    () =>
      !isLinkedWindowOpen() &&
      container.querySelector(
        '[data-message-id="fixture-first-linked-message"]',
      ) === null &&
      container.querySelector('[data-message-id="fixture-window-tail-0"]') !==
        null,
  )
  act(() => {
    refreshLatestAgain?.()
  })
  await waitForState(() => latestRefreshRequests.length === 2)
  act(() => {
    clearSecondLink?.()
  })
  await waitForState(() => latestRefreshRequests.length === 3)
  act(() => {
    reopenSecondLink?.()
  })
  await waitForState(
    () =>
      fetcher.mock.calls.filter(([input]) =>
        requestUrl(input).endsWith(
          '/messages?around=fixture-second-linked-message',
        ),
      ).length === 2 && latestRefreshRequests.length === 4,
  )

  const snapshot = () => ({
    linkedWindowOpen: isLinkedWindowOpen(),
    linkedWindowMessageCount: container.querySelectorAll(
      '[data-message-id="fixture-first-linked-message"]',
    ).length,
    latestMessages: {
      count: container.querySelectorAll(
        '[data-message-id^="fixture-window-tail-"]',
      ).length,
      first: container
        .querySelector('[data-message-id="fixture-window-tail-0"]')
        ?.textContent.replace('Copy link', ''),
      last: container
        .querySelector('[data-message-id="fixture-window-tail-99"]')
        ?.textContent.replace('Copy link', ''),
    },
    lookupFailures: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.includes('around=fixture-second-linked-message'))
      .length,
    latestRefreshCount: latestRefreshRequests.length,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    linkedWindowOpen: false,
    linkedWindowMessageCount: 0,
    latestMessages: {
      count: 100,
      first: 'Tail message 0.',
      last: 'Tail message 99.',
    },
    lookupFailures: 2,
    latestRefreshCount: 4,
    alert: 'Could not open the linked message. Reopen the link to retry.',
  })
})

it.each([
  {
    scenario: 'the latest poll has added messages since the prior refresh',
    additionalLatestMessages: 3,
    includesQueuedUser: false,
  },
  {
    scenario: 'a queued user item sits outside transcript offsets',
    additionalLatestMessages: 0,
    includesQueuedUser: true,
  },
])(
  'keeps the linked window and latest boundary contiguous when $scenario',
  async ({ additionalLatestMessages, includesQueuedUser }) => {
    const linkedMessageId = 'fixture-boundary-message-20'
    const epoch = 'fixture-boundary-epoch'
    const queuedUser: ChatItem = {
      type: 'queued_user',
      content: [{ type: 'text', text: 'A pending transcript item.' }],
      queuedPromptId: 'fixture-boundary-queued-prompt',
    }
    const makeLatestMessages = (count: number) => [
      ...Array.from({ length: count }, (_, offset) => ({
        type: 'assistant' as const,
        id: `fixture-boundary-message-${String(100 + offset)}`,
        text: `Latest message ${String(100 + offset)}.`,
      })),
      ...(includesQueuedUser ? [queuedUser] : []),
    ]
    const staleLatestMessages = makeLatestMessages(100)
    const refreshedLatestMessages = makeLatestMessages(
      100 + additionalLatestMessages,
    )
    const aroundTotal = 200 + additionalLatestMessages
    const staleTotal = 200 + (includesQueuedUser ? 1 : 0)
    const aroundMessages = Array.from({ length: 41 }, (_, index) => ({
      type: 'assistant' as const,
      id: `fixture-boundary-message-${String(index)}`,
      text: `Around message ${String(index)}.`,
    }))
    const gapMessages = Array.from({ length: 59 }, (_, offset) => ({
      type: 'assistant' as const,
      id: `fixture-boundary-message-${String(41 + offset)}`,
      text: `Gap message ${String(41 + offset)}.`,
    }))
    const fetcher = vi.fn<typeof fetch>((input) => {
      const url = requestUrl(input)
      if (url.includes('around=fixture-boundary-message-20')) {
        return Promise.resolve(
          jsonResponse({
            ...messagesResponse(aroundMessages, [], {
              start: 0,
              total: aroundTotal,
              epoch,
            }),
            newerCount: aroundTotal - aroundMessages.length,
          }),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(staleLatestMessages, [], {
              start: 100,
              total: staleTotal,
              epoch,
              stableStart: 100,
              stableEnd: staleTotal,
              stableDigest: 'fixture-boundary-digest-before',
            }),
          ),
        )
      }
      if (url.includes('stableDigest=fixture-boundary-digest-before')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(refreshedLatestMessages, [], {
              start: 100,
              total: aroundTotal + (includesQueuedUser ? 1 : 0),
              epoch,
              stableStart: 100,
              stableEnd: aroundTotal + (includesQueuedUser ? 1 : 0),
              stableDigest: 'fixture-boundary-digest-after',
            }),
          ),
        )
      }
      if (url.includes('from=41&limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(gapMessages, [], {
              start: 41,
              total: aroundTotal,
              epoch,
            }),
          ),
        )
      }
      if (url.endsWith('/actions'))
        return Promise.resolve(jsonResponse(actions))
      return Promise.resolve(jsonResponse({}))
    })
    vi.stubGlobal('fetch', fetcher)
    vi.stubGlobal('IntersectionObserver', undefined)
    let openLinkedMessage: (() => void) | undefined

    function LinkedBoundaryHarness() {
      const [messageId, setMessageId] = useState<string | null>(null)
      const [refreshKey, setRefreshKey] = useState(0)
      openLinkedMessage = () => {
        setMessageId(linkedMessageId)
        setRefreshKey(1)
      }
      return (
        <ConversationPane
          session={session}
          refreshKey={refreshKey}
          sessionTreeRefreshKey={0}
          linkedMessage={
            messageId === null
              ? null
              : { id: messageId, onConsumed: () => undefined }
          }
          onSelectSession={() => undefined}
        />
      )
    }

    root = createRoot(container)
    act(() => {
      root?.render(
        <SessionOperationProvider>
          <LinkedBoundaryHarness />
        </SessionOperationProvider>,
      )
    })
    await waitForState(
      () =>
        container.querySelector(
          '[data-message-id="fixture-boundary-message-199"]',
        ) !== null,
    )
    act(() => {
      openLinkedMessage?.()
    })
    await waitForState(
      () =>
        container.querySelector(`[data-message-id="${linkedMessageId}"]`) !==
          null &&
        container.querySelector(
          `[data-message-id="fixture-boundary-message-${String(199 + additionalLatestMessages)}"]`,
        ) !== null,
    )
    if (
      !fetcher.mock.calls.some(([input]) =>
        requestUrl(input).includes('from=41&limit=100'),
      ) &&
      container.querySelector('.conversation-message-gap') !== null
    ) {
      scrollMessageGapIntoView()
    }
    await waitForState(
      () => container.querySelector('.conversation-message-gap') === null,
    )

    const expectedTranscriptCount = 200 + additionalLatestMessages
    const expectedIds = Array.from(
      { length: expectedTranscriptCount },
      (_, index) => `fixture-boundary-message-${String(index)}`,
    )
    const snapshot = () => ({
      gap:
        container.querySelector('.conversation-message-gap')?.textContent ??
        null,
      messageIds: Array.from(
        container.querySelectorAll<HTMLElement>(
          '[data-message-id^="fixture-boundary-message-"]',
        ),
        (element) => element.dataset['messageId'],
      ),
      queuedUserCount: container.querySelectorAll('.chat-user-group').length,
      gapRequests: fetcher.mock.calls
        .map(([input]) => requestUrl(input))
        .filter((url) => url.includes('from=41&limit=100')),
    })
    expect(snapshot()).toEqual({
      gap: null,
      messageIds: expectedIds,
      queuedUserCount: includesQueuedUser ? 1 : 0,
      gapRequests: [
        `/api/sessions/sample-session/messages?from=41&limit=100&epoch=${epoch}`,
      ],
    })
  },
)

it('shows the requested page count and singular gap labels while loading', async () => {
  const epoch = 'fixture-gap-loading-count-epoch'
  const targetId = 'fixture-gap-loading-count-linked-message'
  const target = {
    type: 'assistant' as const,
    id: targetId,
    text: 'The linked message.',
  }
  const latestMessages = Array.from({ length: 100 }, (_, offset) => {
    const index = 102 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-gap-loading-count-message-${String(index)}`,
      text: `Latest message ${String(index)}.`,
    }
  })
  const firstGapPage = Array.from({ length: 100 }, (_, offset) => {
    const index = 1 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-gap-loading-count-message-${String(index)}`,
      text: `Gap message ${String(index)}.`,
    }
  })
  const lastGapPage = [
    {
      type: 'assistant' as const,
      id: 'fixture-gap-loading-count-message-101',
      text: 'Gap message 101.',
    },
  ]
  let finishFirstPage: ((response: Response) => void) | undefined
  let finishLastPage: ((response: Response) => void) | undefined
  const messageRequestPaths: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) messageRequestPaths.push(url)
    if (url.endsWith(`/messages?around=${targetId}`)) {
      return Promise.resolve(
        jsonResponse({
          ...messagesResponse([target], [], { start: 0, total: 202, epoch }),
          newerCount: 201,
        }),
      )
    }
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(latestMessages, [], {
            start: 102,
            total: 202,
            epoch,
            stableStart: 102,
            stableEnd: 202,
            stableDigest: 'fixture-gap-loading-count-digest',
          }),
        ),
      )
    }
    if (url.includes('from=1&limit=100')) {
      return new Promise<Response>((resolve) => {
        finishFirstPage = resolve
      })
    }
    if (url.includes('from=101&limit=100')) {
      return new Promise<Response>((resolve) => {
        finishLastPage = resolve
      })
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          linkedMessage={{ id: targetId, onConsumed: () => undefined }}
          onSelectSession={() => undefined}
        />
      </SessionOperationProvider>,
    )
  })

  await waitForState(
    () =>
      container.querySelector('.conversation-message-gap-copy')?.textContent ===
      '101 messages not loaded · they load when you scroll here',
  )
  const labels = [
    container.querySelector('.conversation-message-gap-copy')?.textContent ??
      null,
  ]
  scrollMessageGapIntoView()
  await waitForState(() => finishFirstPage !== undefined)
  labels.push(
    container.querySelector('.conversation-message-gap-copy')?.textContent ??
      null,
  )
  await act(async () => {
    finishFirstPage?.(
      jsonResponse(
        messagesResponse(firstGapPage, [], { start: 1, total: 202, epoch }),
      ),
    )
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  await waitForState(
    () =>
      container.querySelector('.conversation-message-gap-copy')?.textContent ===
      '1 message not loaded · they load when you scroll here',
  )
  labels.push(
    container.querySelector('.conversation-message-gap-copy')?.textContent ??
      null,
  )
  scrollMessageGapIntoView()
  await waitForState(() => finishLastPage !== undefined)
  labels.push(
    container.querySelector('.conversation-message-gap-copy')?.textContent ??
      null,
  )
  await act(async () => {
    finishLastPage?.(
      jsonResponse(
        messagesResponse(lastGapPage, [], { start: 101, total: 202, epoch }),
      ),
    )
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  await waitForState(
    () => container.querySelector('.conversation-message-gap') === null,
  )

  const snapshot = () => ({
    labels,
    pageRequests: messageRequestPaths.filter((url) => url.includes('from=')),
  })
  expect(snapshot()).toEqual({
    labels: [
      '101 messages not loaded · they load when you scroll here',
      'Loading 100 messages…',
      '1 message not loaded · they load when you scroll here',
      'Loading 1 message…',
    ],
    pageRequests: [
      `/api/sessions/sample-session/messages?from=1&limit=100&epoch=${epoch}`,
      `/api/sessions/sample-session/messages?from=101&limit=100&epoch=${epoch}`,
    ],
  })
})

it('bounds older pages in the linked message window', async () => {
  const epoch = 'fixture-retained-window-epoch'
  const linkedMessages = Array.from({ length: 41 }, (_, offset) => {
    const index = 300 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-retained-message-${String(index)}`,
      text: `Linked message ${String(index)}.`,
    }
  })
  const latestMessages = [
    {
      type: 'assistant' as const,
      id: 'fixture-retained-message-999',
      text: 'Latest message.',
    },
  ]
  const olderPageSpecs = [
    {
      before: 300,
      start: 200,
      cursor: 'fixture-retained-cursor-0',
      next: 'fixture-retained-cursor-1',
    },
    {
      before: 200,
      start: 100,
      cursor: 'fixture-retained-cursor-1',
      next: 'fixture-retained-cursor-2',
    },
    {
      before: 100,
      start: 0,
      cursor: 'fixture-retained-cursor-2',
      next: 'fixture-retained-cursor-3',
    },
  ]
  const oldestPageCursor = olderPageSpecs[0]?.cursor
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('around=fixture-retained-message-320')) {
      return Promise.resolve(
        jsonResponse({
          ...messagesResponse(linkedMessages, [], {
            start: 300,
            total: 1000,
            epoch,
            ...(oldestPageCursor === undefined
              ? {}
              : { olderCursor: oldestPageCursor }),
          }),
          newerCount: 659,
        }),
      )
    }
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(latestMessages, [], {
            start: 999,
            total: 1000,
            epoch,
            stableStart: 999,
            stableEnd: 1000,
            stableDigest: 'fixture-retained-latest-digest',
          }),
        ),
      )
    }
    const olderPage = olderPageSpecs.find(
      ({ before, cursor }) =>
        url.includes(`before=${String(before)}&`) &&
        url.includes(`olderCursor=${cursor}`),
    )
    if (olderPage !== undefined) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(
            Array.from({ length: 100 }, (_, offset) => {
              const index = olderPage.start + offset
              return {
                type: 'assistant' as const,
                id: `fixture-retained-message-${String(index)}`,
                text: `Older message ${String(index)}.`,
              }
            }),
            [],
            {
              start: olderPage.start,
              total: 1000,
              epoch,
              olderCursor: olderPage.next,
            },
          ),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          linkedMessage={{
            id: 'fixture-retained-message-320',
            onConsumed: () => undefined,
          }}
          onSelectSession={() => undefined}
        />
      </SessionOperationProvider>,
    )
  })
  await waitForMessagePage(
    () => container.querySelector('.conversation-load-older') !== null,
    'fixture-retained-message-999',
  )

  for (const { before, start, cursor } of olderPageSpecs) {
    act(() => {
      container
        .querySelector<HTMLButtonElement>('.conversation-load-older')
        ?.click()
    })
    await waitForMessagePage(
      () =>
        fetcher.mock.calls.some(([input]) =>
          requestUrl(input).includes(
            `before=${String(before)}&limit=100&epoch=${epoch}&olderCursor=${cursor}`,
          ),
        ),
      `fixture-retained-message-${String(start + 99)}`,
    )
  }

  const snapshot = () => {
    const messageIds = Array.from(
      container.querySelectorAll<HTMLElement>(
        '[data-message-id^="fixture-retained-message-"]',
      ),
      (element) => element.dataset['messageId'],
    )
    return {
      messageCount: messageIds.length,
      linkedMessageVisible:
        container.querySelector(
          '[data-message-id="fixture-retained-message-320"]',
        ) !== null,
      oldestVisibleMessageId: messageIds[0],
      latestVisibleMessageId: messageIds.at(-1),
      linkedWindowMessageCount: messageIds.filter((id) => {
        const index = Number(id?.replace('fixture-retained-message-', ''))
        return index >= 41 && index <= 340
      }).length,
      olderControlVisible:
        container.querySelector('.conversation-load-older') !== null,
    }
  }
  expect(snapshot()).toEqual({
    messageCount: 301,
    linkedMessageVisible: true,
    oldestVisibleMessageId: 'fixture-retained-message-41',
    latestVisibleMessageId: 'fixture-retained-message-999',
    linkedWindowMessageCount: 300,
    olderControlVisible: false,
  })
})

it('bounds loaded gap messages while approaching the latest range', async () => {
  const epoch = 'fixture-retained-gap-epoch'
  const aroundMessages = Array.from({ length: 41 }, (_, offset) => {
    const index = 300 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-retained-gap-message-${String(index)}`,
      text: `Linked message ${String(index)}.`,
    }
  })
  const latestMessages = [
    {
      type: 'assistant' as const,
      id: 'fixture-retained-gap-message-999',
      text: 'Latest message.',
    },
  ]
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('around=fixture-retained-gap-message-320')) {
      return Promise.resolve(
        jsonResponse({
          ...messagesResponse(aroundMessages, [], {
            start: 300,
            total: 1000,
            epoch,
          }),
          newerCount: 659,
        }),
      )
    }
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(latestMessages, [], {
            start: 999,
            total: 1000,
            epoch,
            stableStart: 999,
            stableEnd: 1000,
            stableDigest: 'fixture-retained-gap-latest-digest',
          }),
        ),
      )
    }
    const from = Number(url.match(/from=(\d+)&/)?.[1])
    if (Number.isInteger(from) && from >= 341 && from < 999) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(
            Array.from({ length: 100 }, (_, offset) => {
              const index = from + offset
              return {
                type: 'assistant' as const,
                id: `fixture-retained-gap-message-${String(index)}`,
                text: `Gap message ${String(index)}.`,
              }
            }),
            [],
            { start: from, total: 1000, epoch },
          ),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          linkedMessage={{
            id: 'fixture-retained-gap-message-320',
            onConsumed: () => undefined,
          }}
          onSelectSession={() => undefined}
        />
      </SessionOperationProvider>,
    )
  })
  await waitForMessagePage(
    () =>
      fetcher.mock.calls.some(([input]) =>
        requestUrl(input).includes('around=fixture-retained-gap-message-320'),
      ),
    'fixture-retained-gap-message-999',
  )

  for (const from of [341, 441, 541, 641, 741, 841]) {
    if (
      !fetcher.mock.calls.some(([input]) =>
        requestUrl(input).includes(`from=${String(from)}&limit=100`),
      ) &&
      container.querySelector('.conversation-message-gap') !== null
    ) {
      scrollMessageGapIntoView()
    }
    await waitForMessagePage(
      () =>
        fetcher.mock.calls.some(([input]) =>
          requestUrl(input).includes(
            `from=${String(from)}&limit=100&epoch=${epoch}`,
          ),
        ),
      `fixture-retained-gap-message-${String(from + 99)}`,
    )
  }

  const snapshot = () => {
    const messageIds = Array.from(
      container.querySelectorAll<HTMLElement>(
        '[data-message-id^="fixture-retained-gap-message-"]',
      ),
      (element) => element.dataset['messageId'] ?? '',
    )
    const indexOf = (id: string) =>
      Number(id.replace('fixture-retained-gap-message-', ''))
    return {
      messageCount: messageIds.length,
      windowMessageCount: messageIds.filter((id) => {
        const index = indexOf(id)
        return index >= 341 && index <= 640
      }).length,
      gapMessageCount: messageIds.filter((id) => {
        const index = indexOf(id)
        return index >= 641 && index <= 940
      }).length,
      firstWindowMessageId: messageIds.find((id) => indexOf(id) === 341),
      lastWindowMessageId: messageIds.find((id) => indexOf(id) === 640),
      firstGapMessageId: messageIds.find((id) => indexOf(id) === 641),
      lastGapMessageId: messageIds.find((id) => indexOf(id) === 940),
      latestMessageId: messageIds.at(-1),
      gapCopy:
        container.querySelector('.conversation-message-gap-copy')
          ?.textContent ?? null,
    }
  }
  expect(snapshot()).toEqual({
    messageCount: 601,
    windowMessageCount: 300,
    gapMessageCount: 300,
    firstWindowMessageId: 'fixture-retained-gap-message-341',
    lastWindowMessageId: 'fixture-retained-gap-message-640',
    firstGapMessageId: 'fixture-retained-gap-message-641',
    lastGapMessageId: 'fixture-retained-gap-message-940',
    latestMessageId: 'fixture-retained-gap-message-999',
    gapCopy: '58 messages not loaded · they load when you scroll here',
  })
}, 30_000)

it('keeps gap image sources aligned after an older page changes epoch', async () => {
  const aroundEpoch = 'fixture-gap-image-around-epoch'
  const imagePath = '/fixture/gap-image.png'
  const servedImagePath =
    '/api/sessions/sample-session/answer-images/fixture-gap-image'
  const targetId = 'fixture-gap-image-linked-message'
  const aroundMessages = Array.from({ length: 41 }, (_, offset) => {
    const index = 100 + offset
    return {
      type: 'assistant' as const,
      id:
        index === 110 ? targetId : `fixture-gap-image-message-${String(index)}`,
      text: `Around message ${String(index)}.`,
    }
  })
  const latestMessages = Array.from({ length: 100 }, (_, offset) => {
    const index = 300 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-gap-image-message-${String(index)}`,
      text: `Latest message ${String(index)}.`,
    }
  })
  const olderMessages = Array.from({ length: 100 }, (_, index) => ({
    type: 'assistant' as const,
    id: `fixture-gap-image-older-${String(index)}`,
    text: `Older message ${String(index)}.`,
  }))
  const gapMessages = Array.from({ length: 159 }, (_, offset) => {
    const index = 141 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-gap-image-message-${String(index)}`,
      text:
        index === 141
          ? `![fixture](${imagePath})`
          : `Gap message ${String(index)}.`,
    }
  })
  const messageRequestPaths: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) messageRequestPaths.push(url)
    if (url.endsWith(`messages?around=${targetId}`)) {
      return Promise.resolve(
        jsonResponse({
          ...messagesResponse(aroundMessages, [], {
            start: 100,
            total: 400,
            epoch: aroundEpoch,
            olderCursor: 'fixture-gap-image-older-cursor',
          }),
          newerCount: 259,
        }),
      )
    }
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(latestMessages, [], {
            start: 300,
            total: 400,
            epoch: aroundEpoch,
            stableStart: 300,
            stableEnd: 400,
            stableDigest: 'fixture-gap-image-latest-digest',
          }),
        ),
      )
    }
    if (url.includes('olderCursor=fixture-gap-image-older-cursor')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(olderMessages, [], {
            start: 0,
            total: 400,
            epoch: 'fixture-gap-image-older-epoch',
          }),
        ),
      )
    }
    if (url.includes(`from=141&limit=100&epoch=${aroundEpoch}`)) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(gapMessages, [], {
            start: 141,
            total: 400,
            epoch: aroundEpoch,
            messageImageSources: {
              '141': { [imagePath]: servedImagePath },
            },
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        linkedMessage={{ id: targetId, onConsumed: () => undefined }}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.conversation-load-older') !== null &&
      container.querySelector(`[data-message-id="${targetId}"]`) !== null &&
      container.querySelector(
        '[data-message-id="fixture-gap-image-message-399"]',
      ) !== null,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  await waitForState(
    () =>
      container.querySelector(
        '[data-message-id="fixture-gap-image-older-0"]',
      ) !== null,
  )
  if (
    !messageRequestPaths.some((url) => url.includes('from=141&limit=100')) &&
    container.querySelector('.conversation-message-gap') !== null
  ) {
    scrollMessageGapIntoView()
  }
  await waitForState(
    () =>
      container
        .querySelector<HTMLImageElement>('.conversation-scroll img')
        ?.getAttribute('src') === servedImagePath,
  )

  const snapshot = () => ({
    messageRequestPaths,
    targetVisible:
      container.querySelector(`[data-message-id="${targetId}"]`) !== null,
    gapVisible: container.querySelector('.conversation-message-gap') !== null,
    imageSource: container
      .querySelector<HTMLImageElement>('.conversation-scroll img')
      ?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({
    messageRequestPaths: [
      `/api/sessions/sample-session/messages?around=${targetId}`,
      '/api/sessions/sample-session/messages?limit=100',
      `/api/sessions/sample-session/messages?before=100&limit=100&epoch=${aroundEpoch}&olderCursor=fixture-gap-image-older-cursor`,
      `/api/sessions/sample-session/messages?from=141&limit=100&epoch=${aroundEpoch}`,
    ],
    targetVisible: true,
    gapVisible: false,
    imageSource: servedImagePath,
  })
})

it('ignores an older page that finishes after gap messages fill the linked window', async () => {
  const aroundEpoch = 'fixture-racing-around-epoch'
  const targetId = 'fixture-racing-linked-message-320'
  const aroundMessages = Array.from({ length: 41 }, (_, offset) => {
    const index = 300 + offset
    return {
      type: 'assistant' as const,
      id: index === 320 ? targetId : `fixture-racing-message-${String(index)}`,
      text: `Around message ${String(index)}.`,
    }
  })
  const latestMessages = Array.from({ length: 100 }, (_, offset) => {
    const index = 900 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-racing-message-${String(index)}`,
      text: `Latest message ${String(index)}.`,
    }
  })
  let finishOlderPage: ((response: Response) => void) | undefined
  const messageRequestPaths: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) messageRequestPaths.push(url)
    if (url.endsWith(`messages?around=${targetId}`)) {
      return Promise.resolve(
        jsonResponse({
          ...messagesResponse(aroundMessages, [], {
            start: 300,
            total: 1000,
            epoch: aroundEpoch,
            olderCursor: 'fixture-racing-older-cursor',
          }),
          newerCount: 659,
        }),
      )
    }
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(latestMessages, [], {
            start: 900,
            total: 1000,
            epoch: aroundEpoch,
            stableStart: 900,
            stableEnd: 1000,
            stableDigest: 'fixture-racing-latest-digest',
          }),
        ),
      )
    }
    if (url.includes('olderCursor=fixture-racing-older-cursor')) {
      return new Promise<Response>((resolve) => {
        finishOlderPage = resolve
      })
    }
    const from = Number(url.match(/from=(\d+)&/)?.[1])
    if (Number.isInteger(from) && from >= 341 && from < 900) {
      const count = Math.min(100, 900 - from)
      return Promise.resolve(
        jsonResponse(
          messagesResponse(
            Array.from({ length: count }, (_, offset) => {
              const index = from + offset
              return {
                type: 'assistant' as const,
                id: `fixture-racing-message-${String(index)}`,
                text: `Gap message ${String(index)}.`,
              }
            }),
            [],
            { start: from, total: 1000, epoch: aroundEpoch },
          ),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        linkedMessage={{ id: targetId, onConsumed: () => undefined }}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.conversation-load-older') !== null &&
      container.querySelector(
        '[data-message-id="fixture-racing-message-999"]',
      ) !== null,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  await waitForState(() => finishOlderPage !== undefined)

  for (const from of [341, 441, 541, 641, 741, 841]) {
    if (
      !messageRequestPaths.some((url) =>
        url.includes(`from=${String(from)}&limit=100`),
      ) &&
      container.querySelector('.conversation-message-gap') !== null
    ) {
      scrollMessageGapIntoView()
    }
    await waitForMessagePage(
      () =>
        messageRequestPaths.some((url) =>
          url.includes(`from=${String(from)}&limit=100&epoch=${aroundEpoch}`),
        ),
      `fixture-racing-message-${String(Math.min(from + 99, 899))}`,
    )
  }
  const staleOlderMessages = Array.from({ length: 100 }, (_, offset) => {
    const index = 200 + offset
    return {
      type: 'assistant' as const,
      id: `fixture-racing-message-${String(index)}`,
      text: `Stale older message ${String(index)}.`,
    }
  })
  await act(async () => {
    finishOlderPage?.(
      jsonResponse(
        messagesResponse(staleOlderMessages, [], {
          start: 200,
          total: 1000,
          epoch: 'fixture-racing-older-epoch',
        }),
      ),
    )
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const expectedMessageIds = Array.from({ length: 700 }, (_, offset) => {
    const index = 300 + offset
    return index === 320 ? targetId : `fixture-racing-message-${String(index)}`
  })
  const snapshot = () => ({
    olderPageRequests: messageRequestPaths.filter((url) =>
      url.includes('olderCursor=fixture-racing-older-cursor'),
    ),
    gapPageRequests: messageRequestPaths.filter((url) => url.includes('from=')),
    messageIds: Array.from(
      container.querySelectorAll<HTMLElement>(
        '[data-message-id^="fixture-racing-"]',
      ),
      (element) => element.dataset['messageId'],
    ),
    gapVisible: container.querySelector('.conversation-message-gap') !== null,
    olderControlVisible:
      container.querySelector('.conversation-load-older') !== null,
    linkedTargetVisible:
      container.querySelector(`[data-message-id="${targetId}"]`) !== null,
  })
  expect(snapshot()).toEqual({
    olderPageRequests: [
      `/api/sessions/sample-session/messages?before=300&limit=100&epoch=${aroundEpoch}&olderCursor=fixture-racing-older-cursor`,
    ],
    gapPageRequests: [
      ...[341, 441, 541, 641, 741, 841].map(
        (from) =>
          `/api/sessions/sample-session/messages?from=${String(from)}&limit=100&epoch=${aroundEpoch}`,
      ),
    ],
    messageIds: expectedMessageIds,
    gapVisible: false,
    olderControlVisible: false,
    linkedTargetVisible: true,
  })
}, 30_000)

it('refreshes an existing latest message while a linked window is open', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-refresh-linked-message',
    text: 'The linked message.',
  }
  const latestMessages = Array.from({ length: 100 }, (_, index) => ({
    type: 'assistant' as const,
    id: `fixture-refresh-latest-${String(index)}`,
    text: `Latest message ${String(index)}.`,
  }))
  const refreshedMessages = latestMessages.map((message, index) =>
    index === latestMessages.length - 1
      ? { ...message, text: 'The latest tool result is now visible.' }
      : message,
  )
  const latestRefreshRequests: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      if (url.includes('around=fixture-refresh-linked-message')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(
              [linkedMessage, ...latestMessages.slice(0, 1)],
              [],
              {
                start: 9,
                total: 110,
                epoch: 'fixture-refresh-around-epoch',
              },
            ),
          ),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(latestMessages, [], {
              start: 10,
              total: 110,
              epoch: 'fixture-refresh-epoch',
              stableStart: 10,
              stableEnd: 110,
              stableDigest: 'fixture-refresh-digest-before',
            }),
          ),
        )
      }
      if (url.includes('stableDigest=fixture-refresh-digest-before')) {
        latestRefreshRequests.push(url)
        return Promise.resolve(
          jsonResponse(
            messagesResponse(refreshedMessages, [], {
              start: 10,
              total: 110,
              epoch: 'fixture-refresh-epoch',
              stableStart: 10,
              stableEnd: 110,
              stableDigest: 'fixture-refresh-digest-after',
            }),
          ),
        )
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderConversation = (refreshKey: number) => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        linkedMessage={{
          id: 'fixture-refresh-linked-message',
          onConsumed: () => {},
        }}
        onSelectSession={() => {}}
      />,
    )
  }
  act(() => {
    renderConversation(0)
  })
  await waitForState(
    () =>
      isLinkedWindowOpen() &&
      container.querySelector('[data-message-id="fixture-refresh-latest-99"]')
        ?.textContent === 'Latest message 99.',
  )

  act(() => {
    renderConversation(1)
  })
  await waitForState(
    () =>
      container.querySelector('[data-message-id="fixture-refresh-latest-99"]')
        ?.textContent === 'The latest tool result is now visible.',
  )

  const snapshot = () => ({
    latestRefreshRequests,
    latestMessageCount: container.querySelectorAll(
      '[data-message-id="fixture-refresh-latest-0"]',
    ).length,
    latestMessage: container
      .querySelector('[data-message-id="fixture-refresh-latest-99"]')
      ?.textContent.replace('Copy link', ''),
  })
  expect(snapshot()).toEqual({
    latestRefreshRequests: [
      '/api/sessions/sample-session/messages?from=10&epoch=fixture-refresh-epoch&stableStart=10&stableEnd=110&stableDigest=fixture-refresh-digest-before',
    ],
    latestMessageCount: 1,
    latestMessage: 'The latest tool result is now visible.',
  })
})

it('drops a linked window when the normal latest poll resets its epoch', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-epoch-poll-linked-message',
    text: 'The linked message.',
  }
  const latestMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-epoch-poll-latest-message',
    text: 'The latest message.',
  }
  let latestEpochChanged = false
  let refreshConversation: (() => void) | undefined
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      if (url.includes('around=fixture-epoch-poll-linked-message')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([linkedMessage], [], {
              start: 0,
              total: 2,
              epoch: 'fixture-poll-epoch-old',
            }),
          ),
        )
      }
      const epoch = latestEpochChanged
        ? 'fixture-poll-epoch-new'
        : 'fixture-poll-epoch-old'
      return Promise.resolve(
        jsonResponse(
          messagesResponse([latestMessage], [], {
            start: 1,
            total: 2,
            epoch,
            epochReset: latestEpochChanged,
            stableStart: 1,
            stableEnd: 2,
            stableDigest: 'fixture-poll-latest-digest',
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function LinkedEpochPollHarness() {
    const [linkedMessageId, setLinkedMessageId] = useState<string | null>(
      'fixture-epoch-poll-linked-message',
    )
    const [refreshKey, setRefreshKey] = useState(0)
    refreshConversation = () => {
      latestEpochChanged = true
      setRefreshKey(1)
    }
    return (
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        linkedMessage={
          linkedMessageId === null
            ? null
            : {
                id: linkedMessageId,
                onConsumed: () => {
                  setLinkedMessageId(null)
                },
              }
        }
        onSelectSession={() => {}}
      />
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <LinkedEpochPollHarness />
      </SessionOperationProvider>,
    )
  })
  await waitForState(
    () =>
      isLinkedWindowOpen() &&
      container.querySelector(
        '[data-message-id="fixture-epoch-poll-latest-message"]',
      ) !== null,
  )
  act(() => {
    refreshConversation?.()
  })
  await waitForState(
    () =>
      !isLinkedWindowOpen() &&
      container.querySelector(
        '[data-message-id="fixture-epoch-poll-linked-message"]',
      ) === null &&
      container.querySelector(
        '[data-message-id="fixture-epoch-poll-latest-message"]',
      ) !== null,
  )

  const snapshot = () => ({
    linkedWindowVisible:
      container.querySelector(
        '[data-message-id="fixture-epoch-poll-linked-message"]',
      ) !== null,
    latestMessageVisible:
      container.querySelector(
        '[data-message-id="fixture-epoch-poll-latest-message"]',
      ) !== null,
    linkedWindowOpen: isLinkedWindowOpen(),
  })
  expect(snapshot()).toEqual({
    linkedWindowVisible: false,
    latestMessageVisible: true,
    linkedWindowOpen: false,
  })
})

it('updates latest-side status and proposal state while a linked window is open', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-state-linked-message',
    text: 'The linked message.',
  }
  const initialLatestMessages: ChatItem[] = [
    { type: 'assistant', id: 'fixture-state-one', text: 'Latest one.' },
    { type: 'assistant', id: 'fixture-state-two', text: 'Latest two.' },
    { type: 'assistant', id: 'fixture-state-three', text: 'Latest three.' },
  ]
  const refreshedLatestMessages: ChatItem[] = [
    {
      type: 'tool_in_progress',
      tool: 'exec',
      target: 'fixture status command',
    },
    proposal,
    question,
  ]
  const latestRefreshRequests: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      if (url.includes('around=fixture-state-linked-message')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([linkedMessage], [], {
              start: 0,
              total: 110,
              epoch: 'fixture-state-epoch',
            }),
          ),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse({
            ...messagesResponse(initialLatestMessages, [], {
              start: 107,
              total: 110,
              epoch: 'fixture-state-epoch',
              stableStart: 107,
              stableEnd: 110,
              stableDigest: 'fixture-state-digest-before',
            }),
            vibeMode: { mode: 'disabled' },
          }),
        )
      }
      if (url.includes('stableDigest=fixture-state-digest-before')) {
        latestRefreshRequests.push(url)
        return Promise.resolve(
          jsonResponse({
            ...messagesResponse(
              refreshedLatestMessages,
              [
                {
                  id: 'fixture-state-task',
                  description: 'Review the fixture output',
                  elapsedSeconds: 128,
                  kind: 'background_task',
                },
              ],
              {
                start: 107,
                total: 110,
                epoch: 'fixture-state-epoch',
                stableStart: 107,
                stableEnd: 110,
                stableDigest: 'fixture-state-digest-after',
                hasUnansweredProposal: true,
                activeQuestionIndex: 109,
              },
            ),
            vibeMode: { mode: 'enabled' },
          }),
        )
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderConversation = (refreshKey: number) => {
    root?.render(
      <ConversationPane
        session={{ ...session, category: 'in_progress' }}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        linkedMessage={{
          id: 'fixture-state-linked-message',
          onConsumed: () => {},
        }}
        onSelectSession={() => {}}
      />,
    )
  }
  act(() => {
    renderConversation(0)
  })
  await waitForState(() => isLinkedWindowOpen())

  act(() => {
    renderConversation(1)
  })
  await waitForState(
    () =>
      container.querySelector('.chat-proposal-card') !== null &&
      container.querySelector('.chat-question-card') !== null &&
      container.querySelector('.vibe-indicator') !== null,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-status-band-toggle')
      ?.click()
  })

  const snapshot = () => ({
    latestRefreshRequests,
    status: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    activeTool: container.querySelector(
      '.conversation-status-band-inline-detail',
    )?.textContent,
    backgroundTaskDetails: Array.from(
      container.querySelectorAll('.conversation-status-band-expanded p'),
      (element) => element.textContent.replace(/ · .+$/, ' · <elapsed>'),
    ),
    vibeMode: container
      .querySelector('.vibe-control-trigger')
      ?.getAttribute('aria-label'),
    proposalPlaceholder: container
      .querySelector<HTMLTextAreaElement>('.conversation-composer textarea')
      ?.getAttribute('placeholder'),
    unansweredQuestionCount: container.querySelectorAll(
      '.chat-question-card[data-has-unanswered-question="true"]',
    ).length,
  })
  expect(snapshot()).toEqual({
    latestRefreshRequests: [
      '/api/sessions/sample-session/messages?from=107&epoch=fixture-state-epoch&stableStart=107&stableEnd=110&stableDigest=fixture-state-digest-before',
    ],
    status: 'Working · 0s',
    activeTool: 'Bash  fixture status command',
    backgroundTaskDetails: [
      'Bash  fixture status command',
      'Review the fixture output · <elapsed>',
    ],
    vibeMode: 'Vibe on',
    proposalPlaceholder: 'Message session',
    unansweredQuestionCount: 1,
  })
})

it('keeps the loaded latest range ahead of the gap as it grows', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-growing-linked-message',
    text: 'The linked message.',
  }
  const initialLatestMessages: ChatItem[] = Array.from(
    { length: 100 },
    (_, index) => ({
      type: 'assistant',
      id: `fixture-growing-latest-${String(index)}`,
      text: `Latest message ${String(index)}.`,
    }),
  )
  const refreshedLatestMessages: ChatItem[] = [
    ...initialLatestMessages,
    {
      type: 'assistant',
      id: 'fixture-growing-latest-100',
      text: 'Latest message 100.',
    },
  ]
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      if (url.includes('around=fixture-growing-linked-message')) {
        return Promise.resolve(
          jsonResponse({
            ...messagesResponse([linkedMessage], [], {
              start: 0,
              total: 300,
              epoch: 'fixture-growing-shared-epoch',
            }),
            newerCount: 299,
          }),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(initialLatestMessages, [], {
              start: 200,
              total: 300,
              epoch: 'fixture-growing-shared-epoch',
              stableStart: 200,
              stableEnd: 300,
              stableDigest: 'fixture-growing-digest-before',
            }),
          ),
        )
      }
      if (url.includes('stableDigest=fixture-growing-digest-before')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(refreshedLatestMessages, [], {
              start: 200,
              total: 301,
              epoch: 'fixture-growing-shared-epoch',
              stableStart: 200,
              stableEnd: 301,
              stableDigest: 'fixture-growing-digest-after',
            }),
          ),
        )
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  root = createRoot(container)
  const renderConversation = (refreshKey: number) => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        linkedMessage={{
          id: 'fixture-growing-linked-message',
          onConsumed: () => {},
        }}
        onSelectSession={() => {}}
      />,
    )
  }
  act(() => {
    renderConversation(0)
  })
  await waitForMessagePage(
    () => container.querySelector('.conversation-message-gap') !== null,
    'fixture-growing-latest-99',
  )

  act(() => {
    renderConversation(1)
  })
  await waitForMessagePage(
    () =>
      fetcher.mock.calls.some(([input]) =>
        requestUrl(input).includes(
          'stableDigest=fixture-growing-digest-before',
        ),
      ),
    'fixture-growing-latest-100',
  )

  const snapshot = () => ({
    linkedWindowOpen: isLinkedWindowOpen(),
    gapVisible: container.querySelector('.conversation-message-gap') !== null,
    firstLatestCount: container.querySelectorAll(
      '[data-message-id="fixture-growing-latest-0"]',
    ).length,
    lastLatestCount: container.querySelectorAll(
      '[data-message-id="fixture-growing-latest-100"]',
    ).length,
    latestMessageCount: container.querySelectorAll(
      '[data-message-id^="fixture-growing-latest-"]',
    ).length,
  })
  expect(snapshot()).toEqual({
    linkedWindowOpen: true,
    gapVisible: true,
    firstLatestCount: 1,
    lastLatestCount: 1,
    latestMessageCount: 101,
  })
})

it('places a queued message after the latest range while a linked window is open', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-queued-linked-message',
    text: 'The linked message.',
  }
  const latestMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-queued-latest-message',
    text: 'The latest message.',
  }
  const aroundMessages: ChatItem[] = Array.from({ length: 41 }, (_, index) =>
    index === 20
      ? linkedMessage
      : {
          type: 'assistant' as const,
          id: `fixture-queued-around-${String(index)}`,
          text: `Around message ${String(index)}.`,
        },
  )
  const latestMessages: ChatItem[] = [
    ...Array.from({ length: 99 }, (_, index) => ({
      type: 'assistant' as const,
      id: `fixture-queued-latest-${String(index)}`,
      text: `Latest message ${String(index)}.`,
    })),
    latestMessage,
  ]
  const queuedMessage = 'A message sent while following the linked window.'
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      if (url.includes('around=fixture-queued-linked-message')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(aroundMessages, [], {
              start: 40,
              total: 200,
              epoch: 'fixture-queued-epoch',
            }),
          ),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(latestMessages, [], {
              start: 100,
              total: 200,
              epoch: 'fixture-queued-epoch',
              stableStart: 100,
              stableEnd: 200,
              stableDigest: 'fixture-queued-digest',
            }),
          ),
        )
      }
    }
    if (url === '/api/sessions/sample-session/messages') {
      return new Promise<Response>(() => undefined)
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          linkedMessage={{
            id: 'fixture-queued-linked-message',
            onConsumed: () => {},
          }}
          onSelectSession={() => {}}
        />
      </SessionOperationProvider>,
    )
  })
  await waitForState(
    () =>
      isLinkedWindowOpen() &&
      container.querySelector(
        '[data-message-id="fixture-queued-latest-message"]',
      ) !== null,
  )
  const composer = requireElement(
    container.querySelector<HTMLTextAreaElement>(
      '.conversation-composer textarea',
    ),
  )
  setTextareaValue(composer, queuedMessage)
  act(() => {
    dispatchKey(composer, 'Enter')
  })
  await waitForState(
    () =>
      container.querySelector('.chat-user-message')?.textContent ===
      queuedMessage,
  )

  const snapshot = () => ({
    messages: Array.from(
      container.querySelectorAll(
        '.conversation-scroll .chat-assistant-message, .conversation-scroll .chat-user-group, .conversation-scroll .conversation-message-gap',
      ),
      (element): string | null => {
        if (element.matches('.conversation-message-gap')) return 'gap'
        if (element.getAttribute('data-message-id') === linkedMessage.id) {
          return 'linked'
        }
        if (element.getAttribute('data-message-id') === latestMessage.id) {
          return 'latest'
        }
        if (
          element.querySelector('.chat-user-message')?.textContent ===
          queuedMessage
        ) {
          return 'queued'
        }
        return null
      },
    ).filter((message): message is string => message !== null),
    queuedOperationPosted: fetcher.mock.calls.some(
      ([input, init]) =>
        requestUrl(input) === '/api/sessions/sample-session/messages' &&
        init?.method === 'POST',
    ),
  })
  expect(snapshot()).toEqual({
    messages: ['linked', 'gap', 'latest', 'queued'],
    queuedOperationPosted: true,
  })
})

it('applies an optimistic answer to a question in the latest range', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-answer-linked-message',
    text: 'The linked message.',
  }
  const latestQuestion: ChatItem = {
    ...question,
    requestId: 'fixture-latest-question',
  }
  const answerRequests: Array<{ url: string; method: string }> = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      if (url.includes('around=fixture-answer-linked-message')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([linkedMessage], [], {
              start: 0,
              total: 11,
              epoch: 'fixture-answer-epoch',
            }),
          ),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([latestQuestion], [], {
              start: 10,
              total: 11,
              epoch: 'fixture-answer-epoch',
              stableStart: 10,
              stableEnd: 11,
              stableDigest: 'fixture-answer-digest',
            }),
          ),
        )
      }
    }
    if (url.endsWith('/answer') && init?.method === 'POST') {
      answerRequests.push({ url, method: init.method })
      return new Promise<Response>(() => undefined)
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          linkedMessage={{
            id: 'fixture-answer-linked-message',
            onConsumed: () => undefined,
          }}
          onSelectSession={() => undefined}
        />
      </SessionOperationProvider>,
    )
  })
  await waitForState(
    () =>
      isLinkedWindowOpen() &&
      container.querySelector('.chat-question-card') !== null,
  )
  setTextareaValue(
    requireElement(
      container.querySelector<HTMLTextAreaElement>(
        '.chat-question-card textarea',
      ),
    ),
    'Free-form response',
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '.chat-question-actions .aw-button--primary',
      )
      ?.click()
  })
  await waitForState(
    () =>
      container.querySelector('.chat-question-answer')?.textContent ===
      'Answer: Free-form response',
  )

  const snapshot = () => ({
    linkedMessage: container
      .querySelector('[data-message-id="fixture-answer-linked-message"]')
      ?.textContent.replace('Copy link', ''),
    latestQuestionAnswer: container.querySelector('.chat-question-answer')
      ?.textContent,
    answerRequests,
  })
  expect(snapshot()).toEqual({
    linkedMessage: 'The linked message.',
    latestQuestionAnswer: 'Answer: Free-form response',
    answerRequests: [
      {
        url: '/api/sessions/sample-session/answer',
        method: 'POST',
      },
    ],
  })
})

it('drops the linked window when loading its gap resets the epoch', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-epoch-linked-message',
    text: 'The linked message.',
  }
  const latestMessages: ChatItem[] = [
    { type: 'assistant', id: 'fixture-rebased-latest', text: 'Latest view.' },
  ]
  const messageRequestPaths: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      messageRequestPaths.push(url)
      if (
        url ===
        '/api/sessions/sample-session/messages?around=fixture-epoch-linked-message'
      ) {
        return Promise.resolve(
          jsonResponse({
            messages: [linkedMessage],
            backgroundTasks: [],
            start: 0,
            total: 3,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-old-epoch',
          }),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(latestMessages, [], {
              start: 2,
              total: 3,
              epoch: 'fixture-old-epoch',
              stableStart: 2,
              stableEnd: 3,
              stableDigest: 'fixture-new-digest',
            }),
          ),
        )
      }
      if (
        url ===
        '/api/sessions/sample-session/messages?from=1&limit=100&epoch=fixture-old-epoch'
      ) {
        return Promise.resolve(
          jsonResponse({
            messages: [],
            backgroundTasks: [],
            start: 0,
            total: 3,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-new-epoch',
            epochReset: true,
          }),
        )
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)

  function LinkedEpochHarness() {
    return (
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        linkedMessage={{
          id: 'fixture-epoch-linked-message',
          onConsumed: () => {},
        }}
        onSelectSession={() => {}}
      />
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <LinkedEpochHarness />
      </SessionOperationProvider>,
    )
  })
  await waitForMessagePage(
    () => container.querySelector('.conversation-message-gap') !== null,
    'fixture-rebased-latest',
  )
  scrollMessageGapIntoView()
  await waitForState(
    () =>
      !isLinkedWindowOpen() &&
      container.querySelector(
        '[data-message-id="fixture-epoch-linked-message"]',
      ) === null,
  )

  const snapshot = () => ({
    messageRequestPaths,
    linkedAnchorVisible:
      container.querySelector(
        '[data-message-id="fixture-epoch-linked-message"]',
      ) !== null,
    latestMessageVisible:
      container.querySelector('[data-message-id="fixture-rebased-latest"]') !==
      null,
    linkedWindowOpen: isLinkedWindowOpen(),
  })
  expect(snapshot()).toEqual({
    messageRequestPaths: [
      '/api/sessions/sample-session/messages?around=fixture-epoch-linked-message',
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?from=1&limit=100&epoch=fixture-old-epoch',
    ],
    linkedAnchorVisible: false,
    latestMessageVisible: true,
    linkedWindowOpen: false,
  })
})

it('loads older linked-window messages with the positive start cursor', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-positive-start-linked-message',
    text: 'The linked message.',
  }
  const olderMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-positive-start-older-message',
    text: 'An older linked-window message.',
  }
  const gapMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-positive-start-gap-message',
    text: 'A message from the gap.',
  }
  const latestMessages: ChatItem[] = Array.from(
    { length: 100 },
    (_, index) => ({
      type: 'assistant',
      id: `fixture-positive-start-latest-${String(index)}`,
      text: `Latest message ${String(index)}.`,
    }),
  )
  const messageRequestPaths: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      messageRequestPaths.push(url)
      if (url.includes('around=fixture-positive-start-linked-message')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([linkedMessage], [], {
              start: 10,
              total: 250,
              epoch: 'fixture-positive-start-around-epoch',
              olderCursor: 'fixture-positive-start-around-cursor',
            }),
          ),
        )
      }
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(latestMessages, [], {
              start: 150,
              total: 250,
              epoch: 'fixture-positive-start-latest-epoch',
            }),
          ),
        )
      }
      if (
        url.endsWith(
          '/messages?from=11&limit=100&epoch=fixture-positive-start-around-epoch',
        )
      ) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([gapMessage], [], {
              start: 11,
              total: 250,
              epoch: 'fixture-positive-start-around-epoch',
            }),
          ),
        )
      }
      if (
        url.endsWith(
          '/messages?before=10&limit=100&epoch=fixture-positive-start-around-epoch&olderCursor=fixture-positive-start-around-cursor',
        )
      ) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([olderMessage], [], {
              start: 0,
              total: 11,
              epoch: 'fixture-positive-start-older-page-epoch',
              olderCursor: 'fixture-positive-start-next-cursor',
            }),
          ),
        )
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        linkedMessage={{
          id: 'fixture-positive-start-linked-message',
          onConsumed: () => {},
        }}
        onSelectSession={() => {}}
      />,
    )
  })
  await waitForState(
    () =>
      isLinkedWindowOpen() &&
      container.querySelector(
        '[data-message-id="fixture-positive-start-linked-message"]',
      ) !== null,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  await waitForState(
    () =>
      container.querySelector(
        '[data-message-id="fixture-positive-start-older-message"]',
      ) !== null,
  )

  const snapshot = () => ({
    olderPageRequests: messageRequestPaths.filter((url) =>
      url.includes('before='),
    ),
    linkedMessages: [
      container
        .querySelector(
          '[data-message-id="fixture-positive-start-older-message"]',
        )
        ?.textContent.replace('Copy link', ''),
      container
        .querySelector(
          '[data-message-id="fixture-positive-start-linked-message"]',
        )
        ?.textContent.replace('Copy link', ''),
    ],
    linkedWindowOpen: isLinkedWindowOpen(),
  })
  expect(snapshot()).toEqual({
    olderPageRequests: [
      '/api/sessions/sample-session/messages?before=10&limit=100&epoch=fixture-positive-start-around-epoch&olderCursor=fixture-positive-start-around-cursor',
    ],
    linkedMessages: ['An older linked-window message.', 'The linked message.'],
    linkedWindowOpen: true,
  })
})

it('refreshes the normal latest conversation after the message link is consumed', async () => {
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-consumed-linked-message',
    text: 'The linked message.',
  }
  const tailMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-consumed-tail-message',
    text: 'A latest message.',
  }
  const polledMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-consumed-polled-message',
    text: 'A refreshed latest message.',
  }
  const messageRequestPaths: string[] = []
  const consumedLinkedMessageIds: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      messageRequestPaths.push(url)
      if (
        url ===
        '/api/sessions/sample-session/messages?around=fixture-consumed-linked-message'
      ) {
        return Promise.resolve(
          jsonResponse({
            messages: [linkedMessage],
            backgroundTasks: [],
            start: 0,
            total: 2,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-consumed-epoch',
          }),
        )
      }
      if (url === '/api/sessions/sample-session/messages?limit=100') {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([tailMessage], [], {
              start: 1,
              total: 2,
              epoch: 'fixture-consumed-epoch',
              stableStart: 1,
              stableEnd: 2,
              stableDigest: 'fixture-consumed-digest-before',
            }),
          ),
        )
      }
      if (
        url ===
        '/api/sessions/sample-session/messages?from=1&epoch=fixture-consumed-epoch&stableStart=1&stableEnd=2&stableDigest=fixture-consumed-digest-before'
      ) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse([tailMessage, polledMessage], [], {
              start: 1,
              total: 3,
              epoch: 'fixture-consumed-epoch',
              stableStart: 1,
              stableEnd: 3,
              stableDigest: 'fixture-consumed-digest-after',
            }),
          ),
        )
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function ConsumedMessageHarness() {
    const [linkedMessageId, setLinkedMessageId] = useState<string | null>(
      'fixture-consumed-linked-message',
    )
    const [refreshKey, setRefreshKey] = useState(0)
    return (
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        linkedMessage={
          linkedMessageId === null
            ? null
            : {
                id: linkedMessageId,
                onConsumed: () => {
                  consumedLinkedMessageIds.push(linkedMessageId)
                  setLinkedMessageId(null)
                  setRefreshKey((current) => current + 1)
                },
              }
        }
        onSelectSession={() => undefined}
      />
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <ConsumedMessageHarness />
      </SessionOperationProvider>,
    )
  })
  await waitForState(() => messageRequestPaths.length === 3)
  await clickBackToLatest()
  await waitForState(
    () =>
      container.querySelector(
        '[data-message-id="fixture-consumed-polled-message"]',
      ) !== null,
  )

  const snapshot = () => ({
    messageRequestPaths,
    consumedLinkedMessageIds,
    refreshedLatestMessageVisible:
      container.querySelector(
        '[data-message-id="fixture-consumed-polled-message"]',
      ) !== null,
    linkedWindowOpen: isLinkedWindowOpen(),
  })
  expect(snapshot()).toEqual({
    messageRequestPaths: [
      '/api/sessions/sample-session/messages?around=fixture-consumed-linked-message',
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?from=1&epoch=fixture-consumed-epoch&stableStart=1&stableEnd=2&stableDigest=fixture-consumed-digest-before',
    ],
    consumedLinkedMessageIds: ['fixture-consumed-linked-message'],
    refreshedLatestMessageVisible: true,
    linkedWindowOpen: false,
  })
})

it('confirms a linked-window message from the normal latest conversation', async () => {
  const queuedPromptId = 'fixture-queued-prompt'
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-linked-message',
    text: 'The linked message.',
  }
  const latestMessages: ChatItem[] = [
    ...Array.from({ length: 99 }, (_, index) => ({
      type: 'assistant' as const,
      id: `fixture-latest-${String(index)}`,
      text: `Latest message ${String(index)}.`,
    })),
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'A prompt already sent.' }],
      queuedPromptId,
    },
  ]
  const messageRequestPaths: string[] = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/messages')) {
      return Promise.resolve(jsonResponse({ queuedPromptId }))
    }
    if (url.includes('/messages?')) {
      messageRequestPaths.push(url)
      if (url.includes('around=fixture-linked-message')) {
        return Promise.resolve(
          jsonResponse({
            messages: [linkedMessage],
            backgroundTasks: [],
            start: 0,
            total: 101,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-linked-epoch',
          }),
        )
      }
      if (
        url.endsWith(`messages?limit=100&pendingPromptIds=${queuedPromptId}`)
      ) {
        return Promise.resolve(
          jsonResponse({
            ...messagesResponse(latestMessages, [], {
              start: 1,
              total: 101,
              epoch: 'fixture-linked-epoch',
              stableStart: 1,
              stableEnd: 101,
              stableDigest: 'fixture-linked-digest',
            }),
          }),
        )
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function PendingMessageHarness() {
    const { pendingOperations, run } = useSessionOperations()
    const [openConversation, setOpenConversation] = useState(false)
    useEffect(() => {
      void run({
        type: 'message',
        sessionId: session.id,
        content: 'A prompt already queued before opening this link.',
        queuedPromptId,
      }).then(() => {
        setOpenConversation(true)
      })
    }, [run])
    return (
      <>
        <output data-testid="pending-message-operations">
          {pendingOperations.map(({ operation }) => operation.type).join('|')}
        </output>
        {openConversation ? (
          <ConversationPane
            session={session}
            refreshKey={0}
            sessionTreeRefreshKey={0}
            linkedMessage={{
              id: 'fixture-linked-message',
              onConsumed: () => undefined,
            }}
            onSelectSession={() => undefined}
          />
        ) : null}
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <PendingMessageHarness />
      </SessionOperationProvider>,
    )
  })
  await waitForState(
    () =>
      isLinkedWindowOpen() &&
      container.querySelector('[data-testid="pending-message-operations"]')
        ?.textContent === '',
  )

  const snapshot = () => ({
    messageRequestPaths,
    pendingOperations: container.querySelector(
      '[data-testid="pending-message-operations"]',
    )?.textContent,
  })
  expect(snapshot()).toEqual({
    messageRequestPaths: [
      `/api/sessions/sample-session/messages?around=fixture-linked-message&pendingPromptIds=${queuedPromptId}`,
      `/api/sessions/sample-session/messages?limit=100&pendingPromptIds=${queuedPromptId}`,
    ],
    pendingOperations: '',
  })
})

it('confirms a message sent in a linked window from the latest refresh', async () => {
  const queuedPromptId = 'fixture-window-prompt'
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-linked-message',
    text: 'The linked message.',
  }
  const initialLatestMessages = Array.from({ length: 100 }, (_, index) => ({
    type: 'assistant' as const,
    id: `fixture-window-latest-${String(index)}`,
    text: `Latest message ${String(index)}.`,
  }))
  const queuedMessage: ChatItem = {
    type: 'queued_user',
    content: [{ type: 'text', text: 'A prompt sent from the linked window.' }],
    queuedPromptId,
  }
  const messageRequestPaths: string[] = []
  let finishLatestRefresh: (response: Response) => void = () => {
    throw new Error('The latest conversation refresh did not start')
  }
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (
      url === '/api/sessions/sample-session/messages' &&
      init?.method === 'POST'
    ) {
      return Promise.resolve(jsonResponse({ queuedPromptId }))
    }
    if (url.includes('/messages?')) {
      messageRequestPaths.push(url)
      if (
        url ===
        '/api/sessions/sample-session/messages?around=fixture-linked-message'
      ) {
        return Promise.resolve(
          jsonResponse({
            messages: [linkedMessage],
            backgroundTasks: [],
            start: 0,
            total: 101,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-linked-epoch',
          }),
        )
      }
      if (url === '/api/sessions/sample-session/messages?limit=100') {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(initialLatestMessages, [], {
              start: 1,
              total: 101,
              epoch: 'fixture-linked-epoch',
              stableStart: 1,
              stableEnd: 101,
              stableDigest: 'fixture-linked-digest',
            }),
          ),
        )
      }
      if (
        url.includes(
          'from=1&epoch=fixture-linked-epoch&stableStart=1&stableEnd=101&stableDigest=fixture-linked-digest&pendingPromptIds=',
        )
      ) {
        return new Promise((resolve) => {
          finishLatestRefresh = resolve
        })
      }
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function PendingOperationsSnapshot() {
    const { pendingOperations } = useSessionOperations()
    return (
      <output data-testid="pending-window-operations">
        {pendingOperations
          .map(({ status, operation }) => `${operation.type}:${status}`)
          .join('|')}
      </output>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <>
          <PendingOperationsSnapshot />
          <ConversationPane
            session={session}
            refreshKey={0}
            sessionTreeRefreshKey={0}
            linkedMessage={{
              id: 'fixture-linked-message',
              onConsumed: () => undefined,
            }}
            onSelectSession={() => undefined}
          />
        </>
      </SessionOperationProvider>,
    )
  })
  await waitForState(() => {
    const composer = container.querySelector<HTMLTextAreaElement>(
      '.conversation-composer textarea',
    )
    return (
      isLinkedWindowOpen() &&
      composer instanceof HTMLTextAreaElement &&
      !composer.disabled
    )
  })

  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>(
      '.conversation-composer textarea',
    ),
  )
  setTextareaValue(textarea, 'A prompt sent from the linked window.')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  await waitForState(
    () =>
      container.querySelector('[data-testid="pending-window-operations"]')
        ?.textContent === 'message:sent' &&
      messageRequestPaths.some((url) => url.includes('pendingPromptIds=')),
  )
  const pollRequest = messageRequestPaths.at(-1)
  const completePoll = finishLatestRefresh
  await act(async () => {
    completePoll(
      jsonResponse({
        messages: [...initialLatestMessages, queuedMessage],
        backgroundTasks: [],
        start: 1,
        total: 102,
        hasUnansweredProposal: false,
        activeQuestionIndex: null,
        epoch: 'fixture-linked-epoch',
        stableStart: 1,
        stableEnd: 102,
        stableDigest: 'fixture-linked-digest-after',
        confirmedQueuedPromptIds: [queuedPromptId],
      }),
    )
    await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('[data-testid="pending-window-operations"]')
        ?.textContent === '',
  )

  const snapshot = () => ({
    requestPaths: messageRequestPaths,
    pollRequest,
    pendingOperations: container.querySelector(
      '[data-testid="pending-window-operations"]',
    )?.textContent,
    queuedMessageTexts: Array.from(
      container.querySelectorAll('.chat-user-group .chat-user-message'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    requestPaths: [
      '/api/sessions/sample-session/messages?around=fixture-linked-message',
      '/api/sessions/sample-session/messages?limit=100',
      `/api/sessions/sample-session/messages?from=1&epoch=fixture-linked-epoch&stableStart=1&stableEnd=101&stableDigest=fixture-linked-digest&pendingPromptIds=${queuedPromptId}`,
    ],
    pollRequest: `/api/sessions/sample-session/messages?from=1&epoch=fixture-linked-epoch&stableStart=1&stableEnd=101&stableDigest=fixture-linked-digest&pendingPromptIds=${queuedPromptId}`,
    pendingOperations: '',
    queuedMessageTexts: ['A prompt sent from the linked window.'],
  })
})

it.each([
  {
    name: 'success',
    response: { exitCode: 0, succeeded: true },
    commandLabel: '! printf safe, ran',
    toast: 'Ran commandprintf safe',
  },
  {
    name: 'nonzero exit',
    response: { exitCode: 1, succeeded: false },
    commandLabel: '! printf safe, exit 1',
    toast: 'Command failed · exit 1printf safeShow output',
  },
  {
    name: 'exit code 124',
    response: { exitCode: 124, succeeded: false },
    commandLabel: '! printf safe, exit 124',
    toast: 'Command failed · exit 124printf safeShow output',
  },
])(
  'executes a bang command from a todo card and reports $name',
  async ({ response, commandLabel, toast }) => {
    const markdown = 'Check `! printf safe`.'
    // Without an earlier timed message, the result line would count as older
    // than the whole conversation and go to the top.
    const request: ChatItem = {
      type: 'user',
      timestamp: '2000-01-01T00:00:00Z',
      text: 'Check the example command.',
    }
    const todo: ChatItem = {
      type: 'todo',
      seq: 1,
      title: 'Review the command result',
      detail: markdown,
      completed: false,
      resolution: null,
      comment: null,
    }
    const commandRequests: Array<{ url: string; body?: unknown }> = []
    let messageFetchCount = 0
    let commandOutputAvailable = false
    const commandResult: ChatItem = {
      type: 'user',
      // Recorded after the command starts, so it has to be later than the click.
      timestamp: '2099-01-01T00:00:00Z',
      text: `Command exited with code ${String(response.exitCode)} in /workspace/example.

Command:
\`\`\`text
$ printf safe
\`\`\`

Output:
\`\`\`text
(empty)
\`\`\``,
    }
    let finishExecute: (response: Response) => void = () => {
      throw new Error('Command execution did not start')
    }
    const fetcher = vi.fn<typeof fetch>((input, init) => {
      const url = requestUrl(input)
      if (url.includes('/messages?')) {
        messageFetchCount += 1
        return Promise.resolve(
          jsonResponse(
            messagesResponse(
              commandOutputAvailable
                ? [request, todo, commandResult]
                : [request, todo],
            ),
          ),
        )
      }
      if (url.endsWith('/actions')) {
        return Promise.resolve(jsonResponse(actions))
      }
      if (url.endsWith('/commands/preview')) {
        const body = typeof init?.body === 'string' ? init.body : '{}'
        commandRequests.push({
          url,
          body: JSON.parse(body),
        })
        return Promise.resolve(jsonResponse({ cwd: '/workspace/example' }))
      }
      if (url.endsWith('/commands/execute')) {
        const body = typeof init?.body === 'string' ? init.body : '{}'
        commandRequests.push({
          url,
          body: JSON.parse(body),
        })
        return Promise.resolve(jsonResponse({ runId: 'run-1' }))
      }
      if (url.includes('/commands/runs/')) {
        commandRequests.push({ url })
        return new Promise((resolve) => {
          finishExecute = resolve
        })
      }
      return Promise.resolve(jsonResponse({}))
    })
    vi.stubGlobal('fetch', fetcher)
    root = createRoot(container)
    act(() => {
      root?.render(
        <AsyncActionFeedbackProvider>
          <ConversationPane
            session={session}
            refreshKey={0}
            sessionTreeRefreshKey={0}
            onSelectSession={() => undefined}
          />
        </AsyncActionFeedbackProvider>,
      )
    })

    const runButton = requireElement(
      (await waitForState(() =>
        Boolean(container.querySelector('.chat-todo-detail button')),
      ))
        ? container.querySelector<HTMLButtonElement>('.chat-todo-detail button')
        : null,
    )
    const messageFetchCountBeforeCommand = messageFetchCount
    const conversationTimelineOrder = () =>
      Array.from(
        container.querySelectorAll(
          '.conversation-scroll .chat-todo-card, .conversation-scroll .async-action-item--line, .conversation-scroll .chat-user-group[data-command-result="true"]',
        ),
        (element) =>
          element.matches('.chat-todo-card')
            ? 'todo'
            : element.matches('.async-action-item--line')
              ? 'command'
              : 'output',
      )
    await runMessageCommand(runButton)
    const commandStarted = await waitForState(
      () =>
        Boolean(document.body.querySelector('.async-action-item--running')) &&
        commandRequests.some(({ url }) => url.includes('/commands/runs/')),
    )
    const runningState = {
      toast: document.body.querySelector('.async-action-toast-stack')
        ?.textContent,
      timelineOrder: conversationTimelineOrder(),
      conversationLine: normalizeAsyncActionLineTime(
        container.querySelector('.async-action-item--line')?.textContent,
      ),
    }
    await act(async () => {
      commandOutputAvailable = true
      finishExecute(jsonResponse({ status: 'finished', ...response }))
      await Promise.resolve()
    })
    const completed = await waitForState(
      () =>
        runButton.getAttribute('aria-label') === commandLabel &&
        messageFetchCount > messageFetchCountBeforeCommand &&
        document.body.querySelector('.async-action-toast-stack')
          ?.textContent === toast,
    )
    const finalState = {
      command: runButton.getAttribute('aria-label'),
      toast: document.body.querySelector('.async-action-toast-stack')
        ?.textContent,
      timelineOrder: conversationTimelineOrder(),
    }
    if (!response.succeeded) {
      const showOutputButton = requireElement(
        Array.from(
          document.body.querySelectorAll<HTMLButtonElement>(
            '.async-action-toast-stack button',
          ),
        ).find((button) => button.textContent === 'Show output') ?? null,
      )
      await act(async () => userEvent.click(showOutputButton))
      await waitForState(
        () =>
          container
            .querySelector('.chat-user-group[data-command-result="true"]')
            ?.getAttribute('data-command-output-highlighted') === 'true',
      )
    }
    const outputNavigation = {
      highlighted:
        container
          .querySelector('.chat-user-group[data-command-result="true"]')
          ?.getAttribute('data-command-output-highlighted') ?? null,
      toastVisible:
        document.body.querySelector('.async-action-item--toast') !== null,
    }

    const getActual = () => ({
      commandStarted,
      runningState,
      commandCompleted: completed,
      conversationRefreshed: messageFetchCount > messageFetchCountBeforeCommand,
      finalState,
      outputNavigation,
      commandRequests,
    })
    expect(getActual()).toEqual({
      commandStarted: true,
      runningState: {
        toast: 'Running commandprintf safeCancel',
        timelineOrder: ['todo', 'command'],
        conversationLine: 'Running command… · <time>',
      },
      commandCompleted: true,
      conversationRefreshed: true,
      finalState: {
        command: commandLabel,
        toast,
        timelineOrder: ['todo', 'output'],
      },
      outputNavigation: {
        highlighted: response.succeeded ? null : 'true',
        toastVisible: response.succeeded,
      },
      commandRequests: [
        // When the frame opens, and when Run is pressed.
        {
          url: '/api/sessions/sample-session/commands/preview',
          body: { messageText: markdown, commands: ['printf safe'] },
        },
        {
          url: '/api/sessions/sample-session/commands/preview',
          body: { messageText: markdown, commands: ['printf safe'] },
        },
        {
          url: '/api/sessions/sample-session/commands/execute',
          body: {
            messageText: markdown,
            commands: ['printf safe'],
            todo: { seq: 1, requiredCommands: [['printf safe']] },
          },
        },
        { url: '/api/sessions/sample-session/commands/runs/run-1' },
      ],
    })
  },
)

it('shows the selected command result instead of a later identical result', async () => {
  const commandResult = (second: string): ChatItem => ({
    type: 'user',
    timestamp: `2026-06-01T12:00:${second}Z`,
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
  const messages = [
    commandResult('01'),
    commandResult('02'),
    commandResult('03'),
  ]
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')

  function CommandOutputActionHarness() {
    const startAsyncAction = useAsyncActionStarter(() => undefined)
    const feedback = useOptionalAsyncActionFeedback()
    return (
      <>
        <button
          type="button"
          onClick={() => {
            startAsyncAction({
              kind: 'command',
              sessionId: session.id,
              sessionTitle: session.title,
              command: "printf 'sample output'",
              run: () =>
                Promise.resolve({
                  status: 'commandFailed',
                  exitCode: 1,
                  commandOutputIndex: 12,
                }),
            })
          }}
        >
          Create failed command result
        </button>
        <output
          data-command-output-count={String(
            feedback?.pendingCommandOutputActionIds.length ?? 0,
          )}
        />
        <ConversationPaneView
          session={session}
          messages={messages}
          start={11}
          actions={actions}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
        />
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <CommandOutputActionHarness />
      </AsyncActionFeedbackProvider>,
    )
  })

  const createActionButton = requireElement(
    container.querySelector<HTMLButtonElement>('button'),
  )
  await act(async () => userEvent.click(createActionButton))
  const showOutputButton = requireElement(
    (await waitForState(() =>
      Array.from(document.body.querySelectorAll('button')).some(
        (button) => button.textContent === 'Show output',
      ),
    ))
      ? (Array.from(
          document.body.querySelectorAll<HTMLButtonElement>('button'),
        ).find((button) => button.textContent === 'Show output') ?? null)
      : null,
  )
  await act(async () => userEvent.click(showOutputButton))
  await waitForState(
    () =>
      container
        .querySelector('.chat-user-group[data-conversation-index="12"]')
        ?.getAttribute('data-command-output-highlighted') === 'true',
  )

  const results = Array.from(
    container.querySelectorAll<HTMLElement>('[data-command-result="true"]'),
  )
  const snapshot = () => ({
    indices: results.map((result) => result.dataset['conversationIndex']),
    highlighted: results.map(
      (result) => result.dataset['commandOutputHighlighted'] ?? null,
    ),
    pendingOutputCount: container
      .querySelector('output')
      ?.getAttribute('data-command-output-count'),
    scrollTargets: scrollIntoView.mock.contexts.map((target) =>
      target instanceof HTMLElement
        ? target.dataset['conversationIndex']
        : null,
    ),
  })
  expect(snapshot()).toEqual({
    indices: ['11', '12', '13'],
    highlighted: [null, 'true', null],
    pendingOutputCount: '0',
    scrollTargets: ['12'],
  })
})

it('drops a request for the output of a failure that has no result', async () => {
  function FailedCommandHarness() {
    const startAsyncAction = useAsyncActionStarter(() => undefined)
    const feedback = useOptionalAsyncActionFeedback()
    return (
      <>
        <button
          type="button"
          onClick={() => {
            startAsyncAction({
              kind: 'command',
              sessionId: session.id,
              sessionTitle: session.title,
              command: "printf 'sample output'",
              run: () =>
                Promise.resolve({ status: 'commandFailed', exitCode: 1 }),
            })
          }}
        >
          Create failed command
        </button>
        <output
          data-pending-outputs={JSON.stringify(
            feedback?.pendingCommandOutputActionIds,
          )}
        />
        <ConversationPaneView
          session={session}
          messages={[]}
          start={0}
          actions={actions}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
        />
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <FailedCommandHarness />
      </AsyncActionFeedbackProvider>,
    )
  })

  await act(async () =>
    userEvent.click(
      requireElement(container.querySelector<HTMLButtonElement>('button')),
    ),
  )
  const showOutputButton = () =>
    Array.from(
      document.body.querySelectorAll<HTMLButtonElement>('button'),
    ).find((button) => button.textContent === 'Show output') ?? null
  await waitForState(() => showOutputButton() !== null)
  await act(async () => userEvent.click(requireElement(showOutputButton())))

  expect(
    container.querySelector('output')?.getAttribute('data-pending-outputs'),
  ).toEqual('[]')
})

it('loads and shows the session tree from the tree endpoint', async () => {
  const treeSession = { ...session, hasSessionTree: true }
  const tree: SessionTreeNode[] = [
    {
      id: session.id,
      parentId: null,
      category: 'in_progress',
      isActive: true,
      kind: null,
      title: session.title,
      preview: 'Delegating the task',
      elapsedSeconds: 20,
      task: null,
      repo: session.repo,
      vibeMode: { mode: 'disabled' },
      pullRequest: null,
    },
    {
      id: 'child-session',
      parentId: session.id,
      category: 'needs_action',
      isActive: true,
      kind: 'Question',
      title: 'Child session',
      preview: 'Waiting for a decision',
      elapsedSeconds: 8,
      task: null,
      repo: session.repo,
      vibeMode: { mode: 'disabled' },
      pullRequest: null,
    },
  ]
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    if (url.endsWith('/tree')) {
      return Promise.resolve(jsonResponse({ revision: 1, sessions: tree }))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={treeSession}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        sessionInfoOpen
        onSelectSession={() => undefined}
      />,
    )
  })

  await waitForState(
    () => container.querySelector('#session-tree-row-child-session') !== null,
  )
  const snapshot = () => ({
    treeRequest: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
    sections: sessionInfoHeadings(),
    rows: Array.from(
      container.querySelectorAll('.session-tree-row .session-tree-title'),
      (row) => row.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    treeRequest: ['/api/sessions/sample-session/tree'],
    sections: ['Tree 2'],
    rows: ['Choose a retry policy', 'Child session'],
  })
})

it('shows a tree request error instead of hiding the Tree section', async () => {
  const treeSession = { ...session, hasSessionTree: true }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    if (url.endsWith('/tree')) {
      return Promise.resolve(jsonResponse({ error: 'Sample tree error' }, 503))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={treeSession}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        sessionInfoOpen
        onSelectSession={() => undefined}
      />,
    )
  })

  await waitForState(() => container.querySelector('[role="alert"]') !== null)
  const snapshot = () => ({
    treeRequest: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
    sections: sessionInfoHeadings(),
    alert: container.querySelector('[role="alert"]')?.textContent,
  })
  expect(snapshot()).toEqual({
    treeRequest: ['/api/sessions/sample-session/tree'],
    sections: ['Tree'],
    alert: 'Could not load the session tree: Sample tree error',
  })
})

it('shows an error when the returned tree omits the selected session', async () => {
  const treeSession = { ...session, hasSessionTree: true }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    if (url.endsWith('/tree')) {
      return Promise.resolve(
        jsonResponse({
          revision: 1,
          sessions: [
            {
              id: 'other-session',
              parentId: null,
              category: 'in_progress',
              isActive: true,
              kind: null,
              title: 'Other session',
              preview: null,
              elapsedSeconds: 0,
              task: null,
              repo: session.repo,
              vibeMode: { mode: 'disabled' },
              pullRequest: null,
            },
            {
              id: 'other-child-session',
              parentId: 'other-session',
              category: 'in_progress',
              isActive: true,
              kind: null,
              title: 'Other child',
              preview: null,
              elapsedSeconds: 0,
              task: null,
              repo: session.repo,
              vibeMode: { mode: 'disabled' },
              pullRequest: null,
            },
          ],
        }),
      )
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={treeSession}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        sessionInfoOpen
        onSelectSession={() => undefined}
      />,
    )
  })

  await waitForState(() => container.querySelector('[role="alert"]') !== null)
  const snapshot = () => ({
    treeRequest: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
    sections: sessionInfoHeadings(),
    alert: container.querySelector('[role="alert"]')?.textContent,
    rows: container.querySelectorAll('.session-tree-row').length,
  })
  expect(snapshot()).toEqual({
    treeRequest: ['/api/sessions/sample-session/tree'],
    sections: ['Tree'],
    alert:
      'Could not load the session tree: The session tree does not contain the selected session.',
    rows: 0,
  })
})

it('reuses cached tree state when navigating within the same tree', async () => {
  const rootSession = treeSession('root-session', 'Root session')
  const childSession = treeSession(
    'child-session',
    'Child session',
    rootSession,
  )
  const grandchildSession = treeSession(
    'grandchild-session',
    'Grandchild session',
    childSession,
  )
  const siblingSession = treeSession(
    'sibling-session',
    'Sibling session',
    rootSession,
  )
  const sessions = [
    rootSession,
    childSession,
    grandchildSession,
    siblingSession,
  ]
  const tree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
    treeNode(grandchildSession.id, childSession.id, grandchildSession.title),
    treeNode(siblingSession.id, rootSession.id, siblingSession.title),
  ]
  const fetcher = inboxFetch(() =>
    Promise.resolve(jsonResponse({ revision: 1, sessions: tree })),
  )
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes(sessions, rootSession)
  await waitForState(
    () =>
      container.querySelector('#session-tree-row-grandchild-session') !== null,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('[aria-label="Collapse Child session"]')
      ?.click()
  })
  renderInboxPanes(sessions, siblingSession)
  const sameTreeNavigation = {
    loading: container.querySelector('.session-tree-feedback')?.textContent,
    currentRow: container.querySelector('.session-tree-row.is-current')?.id,
    focusedRow: container.querySelector('.session-tree-row.is-focused')?.id,
    treeFocused:
      document.activeElement === container.querySelector('.session-tree-list'),
    childExpanded: container
      .querySelector('#session-tree-row-child-session')
      ?.getAttribute('aria-expanded'),
    treeRequests: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
  }

  renderInboxPanes(sessions, grandchildSession)
  const collapsedDescendantNavigation = {
    currentRow: container.querySelector('.session-tree-row.is-current')?.id,
    focusedRow: container.querySelector('.session-tree-row.is-focused')?.id,
    treeFocused:
      document.activeElement === container.querySelector('.session-tree-list'),
    childExpanded: container
      .querySelector('#session-tree-row-child-session')
      ?.getAttribute('aria-expanded'),
    grandchildRow:
      container.querySelector('#session-tree-row-grandchild-session') !== null,
    treeRequests: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
  }

  const snapshot = () => ({
    sameTreeNavigation,
    collapsedDescendantNavigation,
  })
  expect(snapshot()).toEqual({
    sameTreeNavigation: {
      loading: undefined,
      currentRow: 'session-tree-row-sibling-session',
      focusedRow: 'session-tree-row-child-session',
      treeFocused: true,
      childExpanded: 'false',
      treeRequests: ['/api/sessions/root-session/tree'],
    },
    collapsedDescendantNavigation: {
      currentRow: 'session-tree-row-grandchild-session',
      focusedRow: 'session-tree-row-child-session',
      treeFocused: true,
      childExpanded: 'true',
      grandchildRow: true,
      treeRequests: ['/api/sessions/root-session/tree'],
    },
  })
})

it.each(['success', 'failure'] as const)(
  'ignores an older tree request after a newer tree is cached (%s)',
  async (oldRequestResult) => {
    const rootSession = treeSession('root-session', 'Root session')
    const childSession = treeSession(
      'child-session',
      'Child session',
      rootSession,
    )
    const newChildSession = treeSession(
      'new-child-session',
      'New child session',
      childSession,
    )
    const sessions = [rootSession, childSession, newChildSession]
    const oldTree = [
      treeNode(rootSession.id, null, rootSession.title),
      treeNode(childSession.id, rootSession.id, childSession.title),
    ]
    const latestTree = [
      treeNode(childSession.id, null, childSession.title),
      treeNode(newChildSession.id, childSession.id, newChildSession.title),
    ]
    let resolveOldTree: ((response: Response) => void) | undefined
    const oldTreeResponse = new Promise<Response>((resolve) => {
      resolveOldTree = resolve
    })
    const fetcher = inboxFetch((url) => {
      if (url.endsWith(`/${rootSession.id}/tree`)) return oldTreeResponse
      return Promise.resolve(
        jsonResponse({ revision: 2, sessions: latestTree }),
      )
    })
    vi.stubGlobal('fetch', fetcher)

    renderInboxPanes(sessions, rootSession)
    renderInboxPanes(sessions, childSession)
    await waitForState(
      () =>
        container.querySelector('#session-tree-row-new-child-session') !== null,
    )
    await act(async () => {
      resolveOldTree?.(
        oldRequestResult === 'success'
          ? jsonResponse({ revision: 1, sessions: oldTree })
          : jsonResponse({ error: 'Old tree error' }, 503),
      )
      await oldTreeResponse
    })
    renderInboxPanes(sessions, childSession)

    const snapshot = () => ({
      alert: container.querySelector('[role="alert"]')?.textContent,
      currentRow: container.querySelector('.session-tree-row.is-current')?.id,
      newChildRow:
        container.querySelector('#session-tree-row-new-child-session') !== null,
      treeRequests: fetcher.mock.calls
        .map(([input]) => requestUrl(input))
        .filter((url) => url.endsWith('/tree')),
    })
    expect(snapshot()).toEqual({
      alert: undefined,
      currentRow: 'session-tree-row-child-session',
      newChildRow: true,
      treeRequests: [
        '/api/sessions/root-session/tree',
        '/api/sessions/child-session/tree',
      ],
    })
  },
)

it('retains the cached tree after a refresh failure without retrying the same refresh key', async () => {
  const rootSession = treeSession('root-session', 'Root session')
  const childSession = treeSession(
    'child-session',
    'Child session',
    rootSession,
  )
  const siblingSession = treeSession(
    'sibling-session',
    'Sibling session',
    rootSession,
  )
  const sessions = [rootSession, childSession, siblingSession]
  const tree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
    treeNode(siblingSession.id, rootSession.id, siblingSession.title),
  ]
  let resolveRefresh: ((response: Response) => void) | undefined
  const refreshResponse = new Promise<Response>((resolve) => {
    resolveRefresh = resolve
  })
  const fetcher = inboxFetch((url) =>
    url.endsWith(`/${siblingSession.id}/tree`)
      ? refreshResponse
      : Promise.resolve(jsonResponse({ revision: 1, sessions: tree })),
  )
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes(sessions, rootSession)
  await waitForState(
    () => container.querySelector('#session-tree-row-child-session') !== null,
  )
  renderInboxPanes(sessions, siblingSession)
  const requestsBeforeRefresh = fetcher.mock.calls
    .map(([input]) => requestUrl(input))
    .filter((url) => url.endsWith('/tree'))
  const sessionRefreshRevisions = new Map([[siblingSession.id, 1]])
  renderInboxPanes(sessions, siblingSession, sessionRefreshRevisions)
  await act(async () => {
    resolveRefresh?.(jsonResponse({ error: 'Refresh failed' }, 503))
    await refreshResponse
  })
  await waitForState(() => container.querySelector('[role="alert"]') !== null)
  renderInboxPanes(sessions, childSession, sessionRefreshRevisions)

  const snapshot = () => ({
    requestsBeforeRefresh,
    alert: container.querySelector('[role="alert"]')?.textContent,
    currentRow: container.querySelector('.session-tree-row.is-current')?.id,
    childRow:
      container.querySelector('#session-tree-row-child-session') !== null,
    treeRequests: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
  })
  expect(snapshot()).toEqual({
    requestsBeforeRefresh: ['/api/sessions/root-session/tree'],
    alert: 'Could not refresh the session tree: Refresh failed',
    currentRow: 'session-tree-row-child-session',
    childRow: true,
    treeRequests: [
      '/api/sessions/root-session/tree',
      '/api/sessions/sibling-session/tree',
    ],
  })
})

it('removes sessions dropped by a refreshed tree from the cache', async () => {
  const rootSession = treeSession('root-session', 'Root session')
  const childSession = treeSession(
    'child-session',
    'Child session',
    rootSession,
  )
  const grandchildSession = treeSession(
    'grandchild-session',
    'Grandchild session',
    childSession,
  )
  const siblingSession = treeSession(
    'sibling-session',
    'Sibling session',
    rootSession,
  )
  const sessions = [
    rootSession,
    childSession,
    grandchildSession,
    siblingSession,
  ]
  const oldTree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
    treeNode(grandchildSession.id, childSession.id, grandchildSession.title),
    treeNode(siblingSession.id, rootSession.id, siblingSession.title),
  ]
  const updatedTree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
    treeNode(siblingSession.id, rootSession.id, 'Updated sibling session'),
  ]
  const fetcher = inboxFetch((url) =>
    Promise.resolve(
      jsonResponse({
        revision: 2,
        sessions: url.endsWith(`/${rootSession.id}/tree`)
          ? oldTree
          : updatedTree,
      }),
    ),
  )
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes(sessions, rootSession)
  await waitForState(
    () =>
      container.querySelector('#session-tree-row-grandchild-session') !== null,
  )
  const sessionRefreshRevisions = new Map([[siblingSession.id, 1]])
  renderInboxPanes(sessions, siblingSession, sessionRefreshRevisions)
  await waitForState(
    () =>
      container.querySelector(
        '#session-tree-row-sibling-session .session-tree-title',
      )?.textContent === 'Updated sibling session',
  )
  renderInboxPanes(sessions, grandchildSession, sessionRefreshRevisions)
  await waitForState(() => container.querySelector('[role="alert"]') !== null)

  const snapshot = () => ({
    currentRow: container.querySelector('.session-tree-row.is-current')?.id,
    siblingTitle: container.querySelector(
      '#session-tree-row-sibling-session .session-tree-title',
    )?.textContent,
    alert: container.querySelector('[role="alert"]')?.textContent,
    treeRequests: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
  })
  expect(snapshot()).toEqual({
    currentRow: undefined,
    siblingTitle: undefined,
    alert:
      'Could not load the session tree: The session tree does not contain the selected session.',
    treeRequests: [
      '/api/sessions/root-session/tree',
      '/api/sessions/sibling-session/tree',
      '/api/sessions/grandchild-session/tree',
    ],
  })
})

it('loads a different tree after navigating away from a cached tree', async () => {
  const rootSession = treeSession('root-session', 'Root session')
  const childSession = treeSession(
    'child-session',
    'Child session',
    rootSession,
  )
  const otherSession = treeSession('other-session', 'Other session')
  const otherChildSession = treeSession(
    'other-child-session',
    'Other child session',
    otherSession,
  )
  const sessions = [rootSession, childSession, otherSession, otherChildSession]
  const rootTree = [
    treeNode(rootSession.id, null, rootSession.title),
    treeNode(childSession.id, rootSession.id, childSession.title),
  ]
  const otherTree = [
    treeNode(otherSession.id, null, otherSession.title),
    treeNode(otherChildSession.id, otherSession.id, otherChildSession.title),
  ]
  const fetcher = inboxFetch((url) =>
    Promise.resolve(
      jsonResponse({
        revision: 1,
        sessions: url.endsWith(`/${otherSession.id}/tree`)
          ? otherTree
          : rootTree,
      }),
    ),
  )
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes(sessions, rootSession)
  await waitForState(
    () => container.querySelector('#session-tree-row-child-session') !== null,
  )
  renderInboxPanes(sessions, otherSession)
  const otherTreeLoading = container.querySelector(
    '.session-tree-feedback',
  )?.textContent
  await waitForState(
    () =>
      container.querySelector('#session-tree-row-other-child-session') !== null,
  )

  const snapshot = () => ({
    otherTreeLoading,
    currentRow: container.querySelector('.session-tree-row.is-current')?.id,
    otherChildRow:
      container.querySelector('#session-tree-row-other-child-session') !== null,
    treeRequests: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/tree')),
  })
  expect(snapshot()).toEqual({
    otherTreeLoading: 'Loading session tree…',
    currentRow: 'session-tree-row-other-session',
    otherChildRow: true,
    treeRequests: [
      '/api/sessions/root-session/tree',
      '/api/sessions/other-session/tree',
    ],
  })
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  for (const sessionId of renderedSessionIds) {
    clearSessionAttachments(sessionId)
  }
  renderedSessionIds.clear()
  container.remove()
  vi.useRealTimers()
  vi.restoreAllMocks()
  optimizeImageAttachmentMock.mockImplementation((file) =>
    Promise.resolve(file),
  )
  vi.unstubAllGlobals()
  if (originalExecCommand === undefined) {
    Reflect.deleteProperty(document, 'execCommand')
  } else {
    Object.defineProperty(document, 'execCommand', originalExecCommand)
  }
  if (originalClipboard === undefined) {
    Reflect.deleteProperty(navigator, 'clipboard')
  } else {
    Object.defineProperty(navigator, 'clipboard', originalClipboard)
  }
  if (originalVisibilityState === undefined) {
    Reflect.deleteProperty(document, 'visibilityState')
  } else {
    Object.defineProperty(document, 'visibilityState', originalVisibilityState)
  }
})

it('shows pending and sent permission action feedback', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  const renderPermission = (status: 'sending' | 'sent') => {
    renderView(
      onAction,
      session,
      undefined,
      [permission, otherPermission],
      actions,
      false,
      [],
      [],
      false,
      undefined,
      {
        action: 'approve',
        status,
        requestId: 'permission-request-main',
      },
    )
  }
  renderPermission('sending')
  const cards = () =>
    Array.from(container.querySelectorAll('.chat-permission-card'))
  const sending = {
    cards: cards().map((card) => ({
      labels: Array.from(card.querySelectorAll('button')).map(
        (button) => button.textContent,
      ),
      disabled: Array.from(
        card.querySelectorAll<HTMLButtonElement>('button'),
      ).map((button) => button.disabled),
      status:
        card.querySelector('.permission-action-status')?.textContent ?? null,
    })),
  }

  renderPermission('sent')

  const snapshot = () => ({
    sending,
    sent: {
      cards: cards().map((card) => ({
        labels: Array.from(card.querySelectorAll('button')).map(
          (button) => button.textContent,
        ),
        disabled: Array.from(
          card.querySelectorAll<HTMLButtonElement>('button'),
        ).map((button) => button.disabled),
        status:
          card.querySelector('.permission-action-status')?.textContent ?? null,
      })),
    },
  })
  expect(snapshot()).toEqual({
    sending: {
      cards: [
        {
          labels: ['Approving…', 'Reject'],
          disabled: [true, true],
          status: null,
        },
        {
          labels: ['Approve', 'Reject'],
          disabled: [false, false],
          status: null,
        },
      ],
    },
    sent: {
      cards: [
        {
          labels: ['Approve', 'Reject'],
          disabled: [true, true],
          status: 'Approval sent. Waiting for Claude Code…',
        },
        {
          labels: ['Approve', 'Reject'],
          disabled: [false, false],
          status: null,
        },
      ],
    },
  })
})

it('sends the request id from the selected permission card', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [permission, otherPermission])

  act(() => {
    requireElement(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-permission-card .permission-actions button',
      )[2] ?? null,
    ).click()
  })

  expect(onAction.mock.calls).toEqual([
    [
      'permission/approve',
      { requestId: 'permission-request-subagent' },
      { requestId: 'permission-request-subagent' },
    ],
  ])
})

it('copies the session ID from desktop and mobile headers', async () => {
  let copiedText = ''
  const writeText = vi.fn((text: string) => {
    copiedText = text
    return Promise.resolve()
  })
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction)

  const desktopButton = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.conversation-header-copy .session-heading-title-row .conversation-copy-session-id',
    ),
  )
  await act(async () => {
    desktopButton.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  const desktopButtonText = desktopButton.textContent

  renderView(onAction, session, undefined, [], actions, true)
  await openMobileActionsMenu()
  const mobileCopyItem = mobileActionMenuItem('Copy session ID')
  await act(async () => {
    mobileCopyItem.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const snapshot = () => ({
    copiedText,
    writeCalls: writeText.mock.calls,
    desktopButtonText,
    mobileLiveStatus: mobileCopyStatus(),
  })
  expect(snapshot()).toEqual({
    copiedText: session.id,
    writeCalls: [[session.id], [session.id]],
    desktopButtonText: 'Copied',
    mobileLiveStatus: { text: 'Session ID copied', hidden: false },
  })
})

it('copies the session ID through the HTTP-compatible clipboard fallback', async () => {
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: undefined,
  })
  let copiedText = ''
  const copyCommand = vi.fn(() => {
    copiedText =
      Array.from(document.body.querySelectorAll('textarea')).at(-1)?.value ?? ''
    return true
  })
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: copyCommand,
  })
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [],
    actions,
    true,
  )

  await openMobileActionsMenu()
  const copyMenuItem = mobileActionMenuItem('Copy session ID')
  let copyCallsAtClickReturn = 0
  act(() => {
    copyMenuItem.click()
    copyCallsAtClickReturn = copyCommand.mock.calls.length
  })
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const snapshot = () => ({
    copiedText,
    copyCalls: copyCommand.mock.calls,
    copyCallsAtClickReturn,
    temporaryTextareaCount: document.body.querySelectorAll('textarea').length,
    liveStatus: mobileCopyStatus(),
  })
  expect(snapshot()).toEqual({
    copiedText: session.id,
    copyCalls: [['copy']],
    copyCallsAtClickReturn: 1,
    temporaryTextareaCount: 1,
    liveStatus: { text: 'Session ID copied', hidden: false },
  })
})

it('falls back when the Clipboard API rejects the copy request', async () => {
  const writeText = vi.fn(() => Promise.reject(new Error('copy denied')))
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  let copiedText = ''
  const copyCommand = vi.fn(() => {
    copiedText =
      Array.from(document.body.querySelectorAll('textarea')).at(-1)?.value ?? ''
    return true
  })
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: copyCommand,
  })
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [],
    actions,
    true,
  )

  await openMobileActionsMenu()
  const copyMenuItem = mobileActionMenuItem('Copy session ID')
  await act(async () => {
    copyMenuItem.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const snapshot = () => ({
    clipboardCalls: writeText.mock.calls,
    fallbackCalls: copyCommand.mock.calls,
    copiedText,
    liveStatus: mobileCopyStatus(),
  })
  expect(snapshot()).toEqual({
    clipboardCalls: [[session.id]],
    fallbackCalls: [['copy']],
    copiedText: session.id,
    liveStatus: { text: 'Session ID copied', hidden: false },
  })
})

it('announces when neither clipboard method can copy the session ID', async () => {
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: undefined,
  })
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: vi.fn(() => false),
  })
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [],
    actions,
    true,
  )

  await openMobileActionsMenu()
  const copyMenuItem = mobileActionMenuItem('Copy session ID')
  await act(async () => {
    copyMenuItem.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const snapshot = () => ({
    menuClosed:
      container
        .querySelector('button[aria-label="More actions"]')
        ?.getAttribute('aria-expanded') === 'false',
    liveStatus: mobileCopyStatus(),
  })
  expect(snapshot()).toEqual({
    menuClosed: true,
    liveStatus: { text: 'Could not copy session ID', hidden: false },
  })
})

it('announces copy failure and removes the textarea when execCommand throws', async () => {
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: undefined,
  })
  const copyCommand = vi.fn(() => {
    throw new Error('copy unavailable')
  })
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: copyCommand,
  })
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [],
    actions,
    true,
  )

  await openMobileActionsMenu()
  const copyMenuItem = mobileActionMenuItem('Copy session ID')
  await act(async () => {
    copyMenuItem.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const snapshot = () => ({
    copyCalls: copyCommand.mock.calls,
    temporaryTextareaCount: document.body.querySelectorAll('textarea').length,
    liveStatus: mobileCopyStatus(),
  })
  expect(snapshot()).toEqual({
    copyCalls: [['copy']],
    temporaryTextareaCount: 1,
    liveStatus: { text: 'Could not copy session ID', hidden: false },
  })
})

it('sends a selected answer with its request ID', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [question])

  const choiceRow = Array.from(
    container.querySelectorAll<HTMLElement>('.chat-question-choice-row'),
  ).find(
    (row) =>
      row
        .querySelector('.chat-question-choice-text')
        ?.textContent.includes('Window B') === true,
  )
  const choice = requireElement(
    choiceRow?.querySelector<HTMLButtonElement>('button') ?? null,
  )
  act(() => {
    choice.click()
  })

  const submit = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.chat-question-actions button.aw-button--primary',
    ),
  )
  await act(async () => {
    submit.click()
    await Promise.resolve()
  })

  expect(onAction.mock.calls).toEqual([
    [
      'answer',
      {
        requestId: 'ask-request-main',
        answers: { 'Which cache window should be used?': 'Window B' },
      },
    ],
  ])
})

it('skips a question with its request ID', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [question])

  const skip = requireElement(
    Array.from(container.querySelectorAll<HTMLButtonElement>('button')).find(
      (button) => button.textContent.includes('No answer'),
    ) ?? null,
  )
  await act(async () => {
    skip.click()
    await Promise.resolve()
  })

  expect(onAction.mock.calls).toEqual([
    ['answer', { requestId: 'ask-request-main', skip: true }],
  ])
})

it('keeps every pending main and subagent question answerable', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  const subagentQuestion: ChatItem = {
    type: 'question',
    requestId: 'ask-request-subagent',
    questions: [
      {
        ...questionPrompt,
        question: 'Which icon should the helper use?',
      },
    ],
  }
  renderView(onAction, session, undefined, [question, subagentQuestion])

  const cards = Array.from(
    container.querySelectorAll<HTMLElement>('.chat-question-card'),
  )
  const choiceButtons = cards.map((card) =>
    Array.from(
      card.querySelectorAll<HTMLButtonElement>('.chat-question-choices button'),
      (button) => button.disabled,
    ),
  )
  act(() => {
    cards[0]
      ?.querySelector<HTMLButtonElement>('.chat-question-choices button')
      ?.click()
    cards[1]
      ?.querySelector<HTMLButtonElement>('.chat-question-choices button')
      ?.click()
  })
  const submits = cards.map((card) =>
    card.querySelector<HTMLButtonElement>(
      '.chat-question-actions button.aw-button--primary',
    ),
  )
  await act(async () => {
    for (const submit of submits) {
      submit?.click()
      await Promise.resolve()
    }
  })

  const snapshot = () => ({
    choiceButtons,
    requests: onAction.mock.calls,
    cardCount: cards.length,
  })
  expect(snapshot()).toEqual({
    choiceButtons: [
      [false, false],
      [false, false],
    ],
    requests: [
      [
        'answer',
        {
          requestId: 'ask-request-main',
          answers: { 'Which cache window should be used?': 'Window A' },
        },
      ],
      [
        'answer',
        {
          requestId: 'ask-request-subagent',
          answers: { 'Which icon should the helper use?': 'Window A' },
        },
      ],
    ],
    cardCount: 2,
  })
})

it('shows terminal guidance for an unanswered question without a request ID', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  const noRequestQuestion: ChatItem = {
    type: 'question',
    questions: [questionPrompt],
  }
  renderView(onAction, session, undefined, [noRequestQuestion])

  const snapshot = () => ({
    choicesDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button',
      ),
      (button) => button.disabled,
    ),
    terminalMessage: container.querySelector(
      '.conversation-terminal-fallback span',
    )?.textContent,
    submitButton: container.querySelector(
      '.chat-question-actions button.aw-button--primary',
    ),
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    choicesDisabled: [true, true],
    terminalMessage: 'Answer in terminal to continue.',
    submitButton: null,
    actionCalls: [],
  })
})

it('offers no way to answer a cancelled question', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  const cancelledQuestion: ChatItem = {
    type: 'question',
    requestId: 'ask-request-cancelled',
    cancelled: true,
    questions: [questionPrompt],
  }
  renderView(onAction, session, undefined, [cancelledQuestion])
  const row = requireElement(
    container.querySelector<HTMLButtonElement>('.chat-ended-question-toggle'),
  )

  act(() => {
    row.click()
  })
  dispatchKeyInAct(row, '1')
  dispatchKeyInAct(row, 'Escape')

  const snapshot = () => ({
    pendingQuestionCards: container.querySelectorAll('.chat-question-card')
      .length,
    terminalMessage: container.querySelector(
      '.conversation-terminal-fallback span',
    )?.textContent,
    endedCardControls: Array.from(
      container.querySelectorAll(
        '.chat-ended-question-card :is(button, input, textarea)',
      ),
      (control) => control.textContent,
    ),
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    pendingQuestionCards: 0,
    terminalMessage: undefined,
    endedCardControls: [
      'Question ended · No answerWhich cache window should be used?',
    ],
    actionCalls: [],
  })
})

it('keeps the message composer available while a proposal waits for a choice', () => {
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [proposal],
  )

  const snapshot = () => ({
    placeholder: container
      .querySelector<HTMLTextAreaElement>('.conversation-composer textarea')
      ?.getAttribute('placeholder'),
    composerDisabled: container.querySelector<HTMLTextAreaElement>(
      '.conversation-composer textarea',
    )?.disabled,
  })

  expect(snapshot()).toEqual({
    placeholder: 'Message session',
    composerDisabled: false,
  })
})

it('sends Command-Enter from the message composer without answering the proposal', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [proposal])
  act(() => {
    requireElement(
      container.querySelector<HTMLInputElement>('.chat-proposal-option input'),
    ).click()
  })
  const messageField = requireElement(
    container.querySelector<HTMLTextAreaElement>(
      '.conversation-composer textarea',
    ),
  )
  setTextareaValue(messageField, 'Send a direct message.')
  const submitEvent = dispatchKeyInAct(messageField, 'Enter', { metaKey: true })
  await act(async () => {
    await Promise.resolve()
  })

  const snapshot = () => ({
    submitPrevented: submitEvent.defaultPrevented,
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    submitPrevented: true,
    actionCalls: [['messages', { content: 'Send a direct message.' }]],
  })
})

it('shows a selected answer, dims other choices, and renders Markdown', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    {
      ...question,
      questions: [
        {
          ...questionPrompt,
          question: 'Which **retry** policy should be used?',
          choices: [{ label: 'Retry *a few* times' }, { label: 'Retry once' }],
          answer: 'Retry once',
        },
      ],
    },
  ])
  dispatchKeyInAct(window, '1')
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.chat-question-choices button')
      ?.click()
  })

  const card = requireElement(container.querySelector('.chat-question-card'))
  const snapshot = () => ({
    question: card.querySelector('.chat-question-text strong')?.textContent,
    markdownChoice: card.querySelector('.chat-question-choice-text em')
      ?.textContent,
    answer: card.querySelector('.chat-question-answer')?.textContent,
    choices: Array.from(
      card.querySelectorAll<HTMLElement>('.chat-question-choice-row'),
      (row) => {
        const button = requireElement(
          row.querySelector<HTMLButtonElement>('button'),
        )
        return {
          label: row.querySelector('.chat-question-choice-text')?.textContent,
          disabled: button.disabled,
          selected: button.classList.contains('is-selected'),
          dimmed: button.classList.contains('is-unselected'),
          check: row.querySelector('.chat-question-choice-check')?.textContent,
        }
      },
    ),
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    question: 'retry',
    markdownChoice: 'a few',
    answer: undefined,
    choices: [
      {
        label: 'Retry a few times',
        disabled: true,
        selected: false,
        dimmed: true,
        check: undefined,
      },
      {
        label: 'Retry once',
        disabled: true,
        selected: true,
        dimmed: false,
        check: '✓',
      },
    ],
    actionCalls: [],
  })
})

it('shows a freeform answer below the choices', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    {
      ...question,
      questions: [
        {
          ...questionPrompt,
          answer: 'Wait until the next deployment',
        },
      ],
    },
  ])

  const snapshot = () => ({
    answer: container.querySelector('.chat-question-answer')?.textContent,
    selectedChoices: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button.is-selected',
      ),
      (button) => button.textContent,
    ),
    disabledChoices: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button',
      ),
      (button) => button.disabled,
    ),
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    answer: 'Answer: Wait until the next deployment',
    selectedChoices: [],
    disabledChoices: [true, true],
    actionCalls: [],
  })
})

it('sends on Enter and Command-Enter and preserves modified newlines', async () => {
  const completedSends: Array<(succeeded: boolean) => void> = []
  const onAction = vi.fn(
    () =>
      new Promise<boolean>((resolve) => {
        completedSends.push(resolve)
      }),
  )
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )

  setTextareaValue(textarea, 'Use bounded retries')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  await act(async () => {
    completedSends[0]?.(true)
    await Promise.resolve()
  })
  setTextareaValue(textarea, 'Keep this as a draft')
  const altEvent = dispatchKeyInAct(textarea, 'Enter', { altKey: true })
  setTextareaValue(textarea, 'Keep the error visible')
  act(() => {
    dispatchKey(textarea, 'Enter', { metaKey: true })
  })
  await act(async () => {
    completedSends[1]?.(true)
    await Promise.resolve()
  })
  setTextareaValue(textarea, 'Add one more detail')
  const shiftEvent = dispatchKeyInAct(textarea, 'Enter', { shiftKey: true })

  const snapshot = () => ({
    actions: onAction.mock.calls,
    defaultPrevented: [altEvent.defaultPrevented, shiftEvent.defaultPrevented],
  })
  expect(snapshot()).toEqual({
    actions: [
      ['messages', { content: 'Use bounded retries' }],
      ['messages', { content: 'Keep the error visible' }],
    ],
    defaultPrevented: [true, false],
  })
})

it('inserts Alt-Enter at the cursor without sending the message', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Keep this as a draft')
  textarea.focus()
  textarea.setSelectionRange(9, 9)

  await act(async () => {
    await userEvent.keyboard('{Alt>}{Enter}{/Alt}')
  })

  const snapshot = () => ({
    draft: textarea.value,
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    draft: `Keep this
 as a draft`,
    actionCalls: [],
  })
})

it('jumps between own messages with Alt-arrow shortcuts', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    { type: 'user', text: 'An earlier message.' },
    {
      type: 'assistant',
      id: 'fixture-assistant-message',
      text: 'An assistant message.',
    },
    {
      type: 'user_with_content',
      from: 'A linked session',
      content: [{ type: 'text', text: 'A message from another session.' }],
    },
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'A queued message.' }],
    },
    {
      type: 'user_with_content',
      content: [{ type: 'text', text: 'A later message.' }],
    },
  ])

  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const ownMessages = Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
  const earlierMessage = requireElement(ownMessages[0] ?? null)
  const laterMessage = requireElement(ownMessages[2] ?? null)
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  mockConversationMessageBounds(scrollContainer, ownMessages, [
    { top: 40, height: 30 },
    { top: 120, height: 30 },
    { top: 500, height: 30 },
  ])

  const previousEvent = dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  const nextEvent = dispatchKeyInAct(window, 'ArrowDown', { altKey: true })

  const actual = () => ({
    ownMessageTexts: ownMessages.map(
      (message) => message.querySelector('.markdown-message')?.textContent,
    ),
    scrollTargets: scrollIntoView.mock.contexts,
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
    highlightedMessages: ownMessages.map(
      (message) =>
        message.getAttribute('data-own-message-highlighted') === 'true',
    ),
    defaultPrevented: [
      previousEvent.defaultPrevented,
      nextEvent.defaultPrevented,
    ],
  })
  expect(actual()).toEqual({
    ownMessageTexts: [
      'An earlier message.',
      'A queued message.',
      'A later message.',
    ],
    scrollTargets: [earlierMessage, laterMessage],
    scrollOptions: [
      { block: 'start', behavior: 'instant' },
      { block: 'start', behavior: 'instant' },
    ],
    highlightedMessages: [false, false, true],
    defaultPrevented: [true, true],
  })
})

const unloadedOwnEpoch = 'fixture-own-epoch'

function ownMessagePage(
  start: number,
  text: string,
  replies: number,
  newerCount: number,
) {
  return {
    ...messagesResponse(
      [
        { type: 'user', id: `fixture-own-${String(start)}`, text },
        ...Array.from({ length: replies }, (_, offset) => ({
          type: 'assistant' as const,
          id: `fixture-reply-${String(start + offset + 1)}`,
          text: 'A reply.',
        })),
      ],
      [],
      { start, total: 101, epoch: unloadedOwnEpoch },
    ),
    newerCount,
  }
}

function PaneWithLink({
  linkedMessageId,
  refreshKey,
  isMobile = false,
}: {
  linkedMessageId?: string
  refreshKey: number
  isMobile?: boolean
}) {
  const [id, setId] = useState(linkedMessageId)
  // A link that arrives while the pane is mounted.
  useEffect(() => {
    if (linkedMessageId !== undefined) setId(linkedMessageId)
  }, [linkedMessageId])
  const linkedMessage = useMemo(
    () =>
      id === undefined
        ? null
        : {
            id,
            onConsumed: () => {
              setId(undefined)
            },
          },
    [id],
  )
  return (
    <ConversationPane
      session={session}
      refreshKey={refreshKey}
      sessionTreeRefreshKey={0}
      linkedMessage={linkedMessage}
      onSelectSession={() => undefined}
      isMobile={isMobile}
    />
  )
}

function deferredResponse() {
  let resolve: (body: unknown, status?: number) => void = () => undefined
  const response = new Promise<Response>((settle) => {
    resolve = (body, status) => {
      settle(jsonResponse(body, status))
    }
  })
  return {
    response,
    resolve: async (body: unknown, status?: number) => {
      await act(async () => {
        resolve(body, status)
        await new Promise((done) => window.setTimeout(done, 20))
      })
    },
  }
}

function renderPaneWithLink(
  linkedMessageId: string | undefined,
  refreshKey = 0,
  isMobile = false,
) {
  act(() => {
    root?.render(
      <SessionOperationProvider>
        <PaneWithLink
          refreshKey={refreshKey}
          isMobile={isMobile}
          {...(linkedMessageId === undefined ? {} : { linkedMessageId })}
        />
      </SessionOperationProvider>,
    )
  })
}

async function renderLatestOwnMessage(
  respond: (url: string) => Promise<Response> | undefined,
  linkedMessageId?: string,
  latestMessageId = 'fixture-own-100',
  isMobile = false,
) {
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    const response = respond(url)
    if (response !== undefined) return response
    // Pages read while scrolling never arrive, so that the positions stay.
    if (url.includes('&limit=')) return new Promise<Response>(() => undefined)
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(100, 'The latest message.', 0, 0)),
      )
    }
    return Promise.resolve(
      jsonResponse(url.endsWith('/actions') ? actions : {}),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  root = createRoot(container)
  renderPaneWithLink(linkedMessageId, 0, isMobile)
  await waitForMessagePage(() => true, latestMessageId)
  return {
    aroundRequests: () =>
      fetcher.mock.calls
        .map(([input]) => requestUrl(input))
        .filter((url) => url.includes('around=')),
    ownMessageRequests: () =>
      fetcher.mock.calls
        .map(([input]) => requestUrl(input))
        .filter((url) => url.includes('/own-messages')),
  }
}

function renderedMessageIds(selector = '[data-message-id]') {
  return Array.from(
    container.querySelectorAll<HTMLElement>(selector),
    (element) => element.dataset['messageId'],
  )
}

function ownMessageList(positions: number[], count = 100) {
  return {
    count,
    messages: positions.map((index) => ({
      id: `fixture-own-${String(index)}`,
      index,
      text: `Own message ${String(index)}`,
    })),
  }
}

const ownMessageListUrl = `/api/sessions/sample-session/own-messages?before=100&epoch=${unloadedOwnEpoch}`

it('asks for the list of own messages on the iPhone too', async () => {
  const { ownMessageRequests } = await renderLatestOwnMessage(
    (url) =>
      url.includes('/own-messages?')
        ? Promise.resolve(jsonResponse(ownMessageList([10])))
        : undefined,
    undefined,
    'fixture-own-100',
    true,
  )

  expect(ownMessageRequests()).toEqual([ownMessageListUrl])
})

it('walks through own messages that are not loaded with Alt-arrow shortcuts', async () => {
  const secondWindow = deferredResponse()
  let asked = false
  const { ownMessageRequests, aroundRequests } = await renderLatestOwnMessage(
    (url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList([10, 60])))
      }
      if (url.includes('around=fixture-own-10')) {
        asked = true
        return secondWindow.response
      }
      if (url.includes('around=fixture-own-60')) {
        return Promise.resolve(
          jsonResponse(ownMessagePage(60, 'A middle message.', 1, 39)),
        )
      }
      return undefined
    },
  )
  const view = () => ({
    messages: renderedMessageIds(),
    highlighted: highlightedMessageIds(),
  })

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-60'))
  const earlier = view()
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => asked)
  const whileFetching = renderedMessageIds()
  const repeated = dispatchKeyInAct(window, 'ArrowUp', {
    altKey: true,
    repeat: true,
  })
  await secondWindow.resolve(ownMessagePage(10, 'An early message.', 1, 89))
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))
  const earliest = view()
  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-60'))

  const actual = () => ({
    earlier,
    whileFetching,
    repeatedPrevented: repeated.defaultPrevented,
    earliest,
    later: view(),
    ownMessageRequests: ownMessageRequests(),
    aroundRequests: aroundRequests(),
  })
  const middle = {
    messages: ['fixture-own-60', 'fixture-reply-61', 'fixture-own-100'],
    highlighted: ['fixture-own-60'],
  }
  const around = (id: string) =>
    `/api/sessions/sample-session/messages?around=${id}`
  expect(actual()).toEqual({
    earlier: middle,
    whileFetching: middle.messages,
    repeatedPrevented: true,
    earliest: {
      messages: ['fixture-own-10', 'fixture-reply-11', 'fixture-own-100'],
      highlighted: ['fixture-own-10'],
    },
    later: middle,
    ownMessageRequests: [ownMessageListUrl],
    aroundRequests: [
      around('fixture-own-60'),
      around('fixture-own-10'),
      around('fixture-own-60'),
    ],
  })
})

function highlightedMessageIds() {
  return renderedMessageIds('[data-conversation-message-highlighted="true"]')
}

it('moves on from a message of the open window to an earlier one', async () => {
  const { ownMessageRequests } = await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) {
      return Promise.resolve(jsonResponse(ownMessageList([3, 10])))
    }
    if (url.includes('around=fixture-own-10')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
      )
    }
    if (url.includes('around=fixture-own-3')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(3, 'The first message.', 1, 96)),
      )
    }
    return undefined
  })

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-3'))

  const actual = () => ({
    highlighted: highlightedMessageIds(),
    ownMessageRequests: ownMessageRequests(),
  })
  expect(actual()).toEqual({
    highlighted: ['fixture-own-3'],
    ownMessageRequests: [ownMessageListUrl],
  })
})

it('moves on from a message opened while the read after the earlier move was running', async () => {
  const held = deferredResponse()
  let reads = 0
  await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) {
      return Promise.resolve(jsonResponse(ownMessageList([3, 10])))
    }
    if (url.includes('around=fixture-own-10')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
      )
    }
    if (url.includes('around=fixture-own-3')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(3, 'The first message.', 1, 96)),
      )
    }
    // The first read belongs to the move, the second one follows it.
    if (url.includes('/messages?from=') && ++reads === 2) return held.response
    return undefined
  })

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(
    () => highlightedMessageIds().includes('fixture-own-10') && reads === 2,
  )
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  // The second move's read ends in the same React update as this one, so
  // `loading` never renders as true.
  await held.resolve(ownMessagePage(100, 'The latest message.', 0, 0))
  await waitForState(() => highlightedMessageIds().includes('fixture-own-3'))
  const earlier = highlightedMessageIds()
  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))

  const actual = () => ({ earlier, later: highlightedMessageIds() })
  expect(actual()).toEqual({
    earlier: ['fixture-own-3'],
    later: ['fixture-own-10'],
  })
})

function alertText() {
  return container.querySelector('[role="alert"]')?.textContent ?? null
}

type Engine = 'claude' | 'codex'

// Answers as the server does for one conversation. A Claude session counts
// positions from the head of the epoch of each page, a Codex session counts
// those of the latest side from the start of the conversation.
// The lengths are read on each request, so that a test can let it grow.
function conversationServer(conversation: {
  engine: Engine
  own: number[]
  latestLength?: number
  aroundLength?: number
  pagesLength?: number
  // Positions of the messages that carry no id.
  unidentified?: number[]
  // How many messages the older page of a linked window brings.
  olderLength?: number
  // How many messages the older page of the latest side brings.
  latestOlderLength?: number
  // Positions of tool summaries, all with the same content.
  toolSummaries?: number[]
  // Messages that stand at these positions instead.
  rows?: Partial<Record<number, ChatItem>>
}) {
  const {
    engine,
    own,
    unidentified = [],
    toolSummaries = [],
    rows = {},
  } = conversation
  const id = (position: number) => `fixture-message-${String(position)}`
  // The messages in `[first, end)` of a conversation of `length` messages, as
  // counted from `head`.
  const page = ({
    head,
    first,
    end,
    length,
    epoch,
  }: {
    head: number
    first: number
    end: number
    length: number
    epoch?: string
  }) =>
    messagesResponse(
      Array.from({ length: end - first }, (_, offset): ChatItem => {
        const position = first + offset
        const text = `Message ${String(position)}.`
        const row = rows[position]
        if (row !== undefined) return row
        if (unidentified.includes(position)) return { type: 'narration', text }
        if (toolSummaries.includes(position)) {
          return {
            type: 'tool_summary',
            summary: 'Shell ×1',
            operations: [
              { tool: 'exec', target: 'node fixture.js', failed: false },
            ],
          }
        }
        return {
          type: own.includes(position) ? 'user' : 'assistant',
          id: id(position),
          text,
        }
      }),
      [],
      {
        start: first - head,
        total: length - head,
        ...(epoch === undefined ? {} : { epoch, olderCursor: epoch }),
      },
    )
  const respond = (url: string) => {
    const { latestLength = 300, aroundLength = 300, pagesLength } = conversation
    const { pathname, searchParams } = new URL(url, window.location.origin)
    const epoch = searchParams.get('epoch') ?? undefined
    const head = Number(epoch?.split('-')[1] ?? 0)
    if (pathname.endsWith('/own-messages')) {
      const count = head + Number(searchParams.get('before'))
      return {
        count,
        messages: own
          .filter((position) => position < count)
          .map((position) => ({
            id: id(position),
            index: position,
            text: `Message ${String(position)}.`,
          })),
      }
    }
    if (!pathname.endsWith('/messages')) return undefined
    const around = searchParams.get('around')
    if (around !== null) {
      const position = Number(around.split('-')[2])
      const first = Math.max(0, position - 20)
      const end = Math.min(aroundLength, position + 21)
      return {
        ...page({
          head: first,
          first,
          end,
          length: aroundLength,
          epoch: `around-${String(first)}`,
        }),
        newerCount: aroundLength - end,
      }
    }
    const from = searchParams.get('from')
    const limit = searchParams.get('limit')
    // A refresh carries `olderCursor` too.
    if (
      from === null &&
      (searchParams.has('before') || searchParams.has('olderCursor'))
    ) {
      const { olderLength, latestOlderLength } = conversation
      // Older pages arrive only when the test gives them a length.
      if (epoch?.startsWith('around-') !== true) {
        if (latestOlderLength === undefined) return undefined
        // A Codex session has no epoch, and asks with the position itself.
        const end =
          epoch === undefined ? Number(searchParams.get('before')) : head
        const first = end - latestOlderLength
        return page({
          first,
          end,
          length: latestLength,
          ...(epoch === undefined
            ? { head: 0 }
            : { head: first, epoch: `latest-${String(first)}` }),
        })
      }
      if (olderLength === undefined) {
        return undefined
      }
      const first = head - olderLength
      return {
        ...page({
          head: first,
          first,
          end: head,
          length: aroundLength,
          epoch: `around-${String(first)}`,
        }),
        olderCursor: undefined,
      }
    }
    if (from !== null && limit !== null) {
      // Pages of the gap arrive only when the test gives them a length.
      if (pagesLength === undefined) return undefined
      const first = head + Number(from)
      const end = Math.min(pagesLength, first + Number(limit))
      return page({
        head,
        first,
        end,
        length: pagesLength,
        ...(epoch === undefined ? {} : { epoch }),
      })
    }
    if (from !== null) {
      return page({
        head,
        first: head + Number(from),
        end: latestLength,
        length: latestLength,
        ...(epoch === undefined ? {} : { epoch }),
      })
    }
    if (limit === null) return undefined
    const first = latestLength - Number(limit)
    return page({
      first,
      end: latestLength,
      length: latestLength,
      ...(engine === 'claude'
        ? { head: first, epoch: `latest-${String(first)}` }
        : { head: 0 }),
    })
  }
  return (url: string) => {
    const body = respond(url)
    return body === undefined ? undefined : Promise.resolve(jsonResponse(body))
  }
}

function fixtureMessageIds(...ranges: [first: number, last: number][]) {
  return ranges.flatMap(([first, last]) =>
    Array.from(
      { length: last - first + 1 },
      (_, offset) => `fixture-message-${String(first + offset)}`,
    ),
  )
}

function loadedMessages() {
  return {
    ids: renderedMessageIds(),
    gap:
      container.querySelector('.conversation-message-gap-count')?.textContent ??
      null,
  }
}

// Keeps the gap away from the viewport, so that the pane does not read it.
function keepGapUnread() {
  vi.spyOn(
    HTMLDivElement.prototype,
    'getBoundingClientRect',
  ).mockImplementation(function (this: HTMLDivElement) {
    return this.classList.contains('conversation-message-gap')
      ? new DOMRect(0, 100_000)
      : Element.prototype.getBoundingClientRect.call(this)
  })
}

// Moves down, up twice and down twice, and returns where each move led.
async function walkOwnMessages() {
  keepGapUnread()
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
  const keys = [
    'ArrowDown',
    'ArrowUp',
    'ArrowUp',
    'ArrowDown',
    'ArrowDown',
  ] as const
  for (const [step, key] of keys.entries()) {
    dispatchKeyInAct(window, key, { altKey: true })
    await waitForState(() => scrollIntoView.mock.contexts.length > step)
  }
  return scrollIntoView.mock.contexts.map((element) =>
    element instanceof HTMLElement ? element.dataset['messageId'] : null,
  )
}

function loadOlderMessages() {
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
}

async function jumpToOwnMessage(
  key: 'ArrowUp' | 'ArrowDown',
  position: number,
) {
  const id = `fixture-message-${String(position)}`
  dispatchKeyInAct(window, key, { altKey: true })
  await waitForState(() => highlightedMessageIds().includes(id))
  return { highlighted: highlightedMessageIds(), ...loadedMessages() }
}

it.each([
  { engine: 'claude' as const, firstQuery: 'before=0&epoch=latest-200' },
  { engine: 'codex' as const, firstQuery: 'before=200' },
])(
  'jumps between unloaded own messages of a $engine session',
  async ({ engine, firstQuery }) => {
    keepGapUnread()
    const { ownMessageRequests } = await renderLatestOwnMessage(
      conversationServer({ engine, own: [60, 90, 299] }),
      undefined,
      'fixture-message-299',
    )

    const steps = [
      await jumpToOwnMessage('ArrowUp', 90),
      await jumpToOwnMessage('ArrowUp', 60),
      await jumpToOwnMessage('ArrowDown', 90),
    ]

    const actual = () => ({ steps, requests: ownMessageRequests() })
    const around90 = {
      highlighted: ['fixture-message-90'],
      ids: fixtureMessageIds([70, 110], [200, 299]),
      gap: '89 messages not loaded',
    }
    expect(actual()).toEqual({
      steps: [
        around90,
        {
          highlighted: ['fixture-message-60'],
          ids: fixtureMessageIds([40, 80], [200, 299]),
          gap: '119 messages not loaded',
        },
        around90,
      ],
      requests: [`/api/sessions/sample-session/own-messages?${firstQuery}`],
    })
  },
)

it('keeps the gap when messages arrive while a linked page is fetched', async () => {
  keepGapUnread()
  const conversation = {
    engine: 'claude' as const,
    own: [90, 299],
    latestLength: 300,
  }
  await renderLatestOwnMessage(
    conversationServer(conversation),
    undefined,
    'fixture-message-299',
  )
  conversation.latestLength = 310

  await jumpToOwnMessage('ArrowUp', 90)

  expect(loadedMessages()).toEqual({
    ids: fixtureMessageIds([70, 110], [200, 309]),
    gap: '89 messages not loaded',
  })
})

it('counts the gap against the latest messages that have arrived since', async () => {
  keepGapUnread()
  const conversation = {
    engine: 'claude' as const,
    own: [60, 299],
    latestLength: 300,
    pagesLength: 310,
  }
  await renderLatestOwnMessage(
    conversationServer(conversation),
    undefined,
    'fixture-message-299',
  )
  await jumpToOwnMessage('ArrowUp', 60)
  conversation.latestLength = 310
  renderPaneWithLink(undefined, 1)
  await waitForMessagePage(() => true, 'fixture-message-309')

  const gap = requireElement(
    container.querySelector<HTMLElement>('.conversation-message-gap'),
  )
  scrollMessageGapIntoView()
  // Reads one page only.
  Object.defineProperty(gap, 'getBoundingClientRect', {
    configurable: true,
    value: () => new DOMRect(0, 100_000),
  })
  await waitForMessagePage(() => true, 'fixture-message-180')

  expect(loadedMessages()).toEqual({
    ids: fixtureMessageIds([40, 180], [200, 309]),
    gap: '19 messages not loaded',
  })
})

it('opens a Claude session at a linked message far from the latest ones', async () => {
  keepGapUnread()
  await renderLatestOwnMessage(
    conversationServer({ engine: 'claude', own: [299] }),
    'fixture-message-60',
    'fixture-message-299',
  )
  await waitForState(() =>
    highlightedMessageIds().includes('fixture-message-60'),
  )

  expect(loadedMessages()).toEqual({
    ids: fixtureMessageIds([40, 80], [200, 299]),
    gap: '119 messages not loaded',
  })
})

it('joins the messages of a Claude session that overlap the latest ones', async () => {
  await renderLatestOwnMessage(
    conversationServer({ engine: 'claude', own: [190, 299] }),
    undefined,
    'fixture-message-299',
  )

  await jumpToOwnMessage('ArrowUp', 190)

  expect(loadedMessages()).toEqual({
    ids: fixtureMessageIds([170, 299]),
    gap: null,
  })
})

// Reads the gap a page at a time, as scrolling to it does.
async function readGapToEnd() {
  // The count of the gap is hidden while a page of it is loading.
  const gapClosed = () =>
    container.querySelector('.conversation-message-gap') === null
  for (let page = 0; page < 3 && !gapClosed(); page += 1) {
    const before = renderedMessageIds().length
    scrollMessageGapIntoView()
    await waitForState(
      () => gapClosed() || renderedMessageIds().length !== before,
    )
  }
}

it.each([
  {
    conversation: 'the latest page is longer',
    linked: 60,
    latestLength: 310,
    aroundLength: 300,
    first: 40,
    last: 309,
  },
  {
    conversation: 'the linked page is longer',
    linked: 60,
    latestLength: 300,
    aroundLength: 310,
    first: 40,
    last: 299,
  },
  {
    conversation: 'the latest page has grown past a linked page next to it',
    linked: 185,
    latestLength: 310,
    aroundLength: 300,
    first: 165,
    last: 309,
  },
])(
  'reads the gap without losing or repeating messages when $conversation',
  async ({ linked, latestLength, aroundLength, first, last }) => {
    await renderLatestOwnMessage(
      conversationServer({
        engine: 'claude',
        own: [last],
        latestLength,
        aroundLength,
        pagesLength: 310,
      }),
      `fixture-message-${String(linked)}`,
      `fixture-message-${String(last)}`,
    )
    await waitForState(() =>
      highlightedMessageIds().includes(`fixture-message-${String(linked)}`),
    )

    await readGapToEnd()

    expect(loadedMessages()).toEqual({
      ids: fixtureMessageIds([first, last]),
      gap: null,
    })
  },
)

it.each([
  { read: 'the linked page alone', olderLength: undefined, first: 165 },
  { read: 'an older page too', olderLength: 20, first: 145 },
])(
  'drops an overlap without any id found after reading $read',
  async ({ olderLength, first }) => {
    keepGapUnread()
    // Message 205 both ends the linked page and heads the latest one.
    const conversation = {
      engine: 'claude' as const,
      own: [304],
      latestLength: 305,
      aroundLength: 305,
      pagesLength: 305,
      unidentified: [205],
      ...(olderLength === undefined ? {} : { olderLength }),
    }
    const server = conversationServer(conversation)
    // It changes after the linked page is read, so that only a page of the gap
    // tells the overlap.
    const linkedPage = conversationServer({
      ...conversation,
      rows: { 205: { type: 'narration', text: 'Before the change.' } },
    })
    await renderLatestOwnMessage(
      (url) => (url.includes('around=') ? linkedPage : server)(url),
      'fixture-message-185',
      'fixture-message-304',
    )
    await waitForState(() =>
      highlightedMessageIds().includes('fixture-message-185'),
    )
    if (olderLength !== undefined) {
      act(() => {
        container
          .querySelector<HTMLButtonElement>('.conversation-load-older')
          ?.click()
      })
      await waitForState(() =>
        renderedMessageIds().includes(`fixture-message-${String(first)}`),
      )
    }

    await readGapToEnd()

    const actual = () => ({
      ...loadedMessages(),
      unidentified: container.querySelectorAll('.chat-narration-message')
        .length,
    })
    expect(actual()).toEqual({
      ids: fixtureMessageIds([first, 204], [206, 304]),
      gap: null,
      unidentified: 1,
    })
  },
)

const timestampedRow: ChatItem = {
  type: 'narration',
  text: 'Checking the fixture.',
  timestamp: '2020-01-01T10:20:00.000Z',
}
const untimedRow: ChatItem = {
  type: 'event',
  kind: 'hook',
  text: 'Fixture hook ran.',
  failed: false,
}

it.each([
  {
    row: 'a timestamped row',
    message: timestampedRow,
    selector: '.chat-narration-message',
    aroundLength: 305,
  },
  {
    row: 'a timestamped row of a conversation that grew between the pages',
    message: timestampedRow,
    selector: '.chat-narration-message',
    aroundLength: 306,
  },
])(
  'shows $row that alone overlaps the latest messages once',
  async ({ message, selector, aroundLength }) => {
    keepGapUnread()
    // Position 205 both ends the linked page and heads the latest one.
    await renderLatestOwnMessage(
      conversationServer({
        engine: 'claude',
        own: [304],
        latestLength: 305,
        aroundLength,
        rows: { 205: message },
      }),
      'fixture-message-185',
      'fixture-message-304',
    )
    await waitForState(() =>
      highlightedMessageIds().includes('fixture-message-185'),
    )

    const actual = () => ({
      ...loadedMessages(),
      rows: container.querySelectorAll(selector).length,
    })
    expect(actual()).toEqual({
      ids: fixtureMessageIds([165, 204], [206, 304]),
      gap: null,
      rows: 1,
    })
  },
)

it.each([
  { opened: 'on loading', linkedOnLoading: true, aroundLength: 305 },
  { opened: 'after loading', linkedOnLoading: false, aroundLength: 305 },
  {
    opened: 'on loading a conversation that grew between the pages',
    linkedOnLoading: true,
    aroundLength: 306,
  },
])(
  'leaves a message unread for a row without a timestamp that alone overlaps, $opened',
  async ({ linkedOnLoading, aroundLength }) => {
    keepGapUnread()
    await renderLatestOwnMessage(
      conversationServer({
        engine: 'claude',
        own: [304],
        latestLength: 305,
        aroundLength,
        pagesLength: 305,
        rows: { 205: untimedRow },
      }),
      linkedOnLoading ? 'fixture-message-185' : undefined,
      'fixture-message-304',
    )
    if (!linkedOnLoading) renderPaneWithLink('fixture-message-185')
    await waitForState(() =>
      highlightedMessageIds().includes('fixture-message-185'),
    )
    const state = () => ({
      ...loadedMessages(),
      rows: container.querySelectorAll('.chat-event').length,
    })
    const before = state()

    await readGapToEnd()

    const actual = () => ({ before, after: state() })
    const ids = fixtureMessageIds([165, 204], [206, 304])
    expect(actual()).toEqual({
      before: { ids, gap: '1 message not loaded', rows: 1 },
      after: { ids, gap: null, rows: 1 },
    })
  },
)

// Refreshes of the latest side carry `from` too, without a limit.
function isGapRead(url: string) {
  return url.includes('from=') && url.includes('&limit=')
}

it('shows a row without a timestamp once after a page of the gap ends on it', async () => {
  keepGapUnread()
  // The page read from position 106 ends at 205, which heads the latest side.
  const server = conversationServer({
    engine: 'claude',
    own: [304],
    latestLength: 305,
    aroundLength: 305,
    pagesLength: 305,
    rows: { 205: untimedRow },
  })
  let releaseLaterReads: () => void = () => undefined
  const laterReads = new Promise<void>((resolve) => {
    releaseLaterReads = resolve
  })
  let reads = 0
  await renderLatestOwnMessage(
    (url) => {
      const response = server(url)
      if (!isGapRead(url) || response === undefined) return response
      reads += 1
      // Held back to see what the first page leaves on screen.
      return reads === 1 ? response : laterReads.then(() => response)
    },
    'fixture-message-85',
    'fixture-message-304',
  )
  await waitForState(() =>
    highlightedMessageIds().includes('fixture-message-85'),
  )
  const rows = () => container.querySelectorAll('.chat-event').length

  scrollMessageGapIntoView()
  await waitForState(() => renderedMessageIds().includes('fixture-message-204'))
  const afterOnePage = { ids: renderedMessageIds(), rows: rows() }
  releaseLaterReads()
  await readGapToEnd()

  const actual = () => ({
    afterOnePage,
    after: { ...loadedMessages(), rows: rows() },
  })
  expect(actual()).toEqual({
    afterOnePage: { ids: fixtureMessageIds([65, 204], [206, 304]), rows: 1 },
    after: {
      ids: fixtureMessageIds([65, 204], [206, 304]),
      gap: null,
      rows: 1,
    },
  })
})

it('keeps every message when the linked page is cut before the gap is read', async () => {
  keepGapUnread()
  // Two different rows that look the same end the linked page and head the
  // latest side.
  const server = conversationServer({
    engine: 'claude',
    own: [304],
    latestLength: 305,
    aroundLength: 305,
    pagesLength: 305,
    rows: { 105: untimedRow, 205: untimedRow },
  })
  const latest = holdLatestSide(server)
  let reads = 0
  await renderLatestOwnMessage(
    (url) => {
      if (isGapRead(url)) reads += 1
      return latest.respond(url)
    },
    'fixture-message-85',
    'fixture-message-85',
  )

  scrollMessageGapIntoView()
  const readsBeforeLatest = reads
  await latest.release()
  await waitForState(() => renderedMessageIds().includes('fixture-message-304'))
  await readGapToEnd()

  const actual = () => ({
    readsBeforeLatest,
    ...loadedMessages(),
    rows: container.querySelectorAll('.chat-event').length,
  })
  expect(actual()).toEqual({
    readsBeforeLatest: 0,
    ids: fixtureMessageIds([65, 104], [106, 204], [206, 304]),
    gap: null,
    rows: 2,
  })
})

// Answers the first pages and the refreshes of the latest side only once
// released, while every other request is answered as usual.
function holdLatestSide(
  server: (url: string) => Promise<Response> | undefined,
) {
  let resolve: () => void = () => undefined
  const released = new Promise<void>((settle) => {
    resolve = settle
  })
  return {
    respond: (url: string) => {
      const response = server(url)
      const isLatestSide =
        url.includes('/messages?limit=') ||
        (url.includes('/messages?from=') && !url.includes('&limit='))
      return isLatestSide && response !== undefined
        ? released.then(() => response)
        : response
    },
    release: async () => {
      await act(async () => {
        resolve()
        await new Promise((done) => window.setTimeout(done, 20))
      })
    },
  }
}

// Reports every observed element as being on screen.
function stubVisibleIntersectionObserver() {
  vi.stubGlobal(
    'IntersectionObserver',
    class {
      private readonly callback: (
        entries: { isIntersecting: boolean }[],
      ) => void
      constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
        this.callback = callback
      }
      observe() {
        this.callback([{ isIntersecting: true }])
      }
      disconnect() {
        return undefined
      }
    },
  )
}

it('reads the gap on screen without scrolling once the latest side arrives', async () => {
  keepGapUnread()
  const latest = holdLatestSide(
    conversationServer({ engine: 'claude', own: [299], pagesLength: 300 }),
  )
  await renderLatestOwnMessage(
    latest.respond,
    'fixture-message-60',
    'fixture-message-60',
  )
  stubVisibleIntersectionObserver()

  await latest.release()
  await waitForState(
    () => container.querySelector('.conversation-message-gap') === null,
  )

  expect(loadedMessages()).toEqual({
    ids: fixtureMessageIds([40, 299]),
    gap: null,
  })
})

it.each([
  { conversation: 'not loaded yet', linkedOnLoading: true },
  { conversation: 'already loaded', linkedOnLoading: false },
])(
  'counts the gap after an older page that arrives before the latest side of a conversation $conversation',
  async ({ linkedOnLoading }) => {
    keepGapUnread()
    const latest = holdLatestSide(
      conversationServer({
        engine: 'claude',
        own: [90, 299],
        pagesLength: 300,
        olderLength: 20,
      }),
    )
    if (linkedOnLoading) {
      await renderLatestOwnMessage(
        latest.respond,
        'fixture-message-90',
        'fixture-message-90',
      )
    } else {
      // The first page is answered, and the refresh of the jump is held.
      await renderLatestOwnMessage(
        (url) =>
          url.includes('/messages?limit=')
            ? conversationServer({ engine: 'claude', own: [90, 299] })(url)
            : latest.respond(url),
        undefined,
        'fixture-message-299',
      )
      dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
      await waitForState(() =>
        renderedMessageIds().includes('fixture-message-90'),
      )
    }

    loadOlderMessages()
    await waitForState(() =>
      renderedMessageIds().includes('fixture-message-50'),
    )
    const beforeLatest = loadedMessages()
    await latest.release()
    await waitForState(() =>
      renderedMessageIds().includes('fixture-message-299'),
    )
    const opened = loadedMessages()
    await readGapToEnd()

    const actual = () => ({ beforeLatest, opened, read: loadedMessages() })
    const gap = '89 messages not loaded'
    const ids = fixtureMessageIds([50, 110], [200, 299])
    expect(actual()).toEqual({
      beforeLatest: {
        ids: linkedOnLoading ? fixtureMessageIds([50, 110]) : ids,
        gap,
      },
      opened: { ids, gap },
      read: { ids: fixtureMessageIds([50, 299]), gap: null },
    })
  },
)

// Fails the first page of the latest side, so that a linked window opens alone,
// and holds the retry that follows until released.
function failFirstLatestPage(
  server: (url: string) => Promise<Response> | undefined,
) {
  const latest = holdLatestSide(server)
  let failed = false
  return {
    respond: (url: string) => {
      if (failed || !url.includes('/messages?limit=')) {
        return latest.respond(url)
      }
      failed = true
      return Promise.resolve(jsonResponse({ error: 'fixture_failure' }, 500))
    },
    release: latest.release,
  }
}

it('reads the gap only once the latest side loads after failing', async () => {
  keepGapUnread()
  const server = failFirstLatestPage(
    conversationServer({ engine: 'claude', own: [299], pagesLength: 300 }),
  )
  let reads = 0
  await renderLatestOwnMessage(
    (url) => {
      if (isGapRead(url)) reads += 1
      return server.respond(url)
    },
    'fixture-message-60',
    'fixture-message-60',
  )
  await waitForState(() => alertText() !== null)
  scrollMessageGapIntoView()
  const readsBeforeLatest = reads

  await server.release()
  await waitForState(() => renderedMessageIds().includes('fixture-message-299'))
  await readGapToEnd()

  const actual = () => ({ readsBeforeLatest, ...loadedMessages() })
  expect(actual()).toEqual({
    readsBeforeLatest: 0,
    ids: fixtureMessageIds([40, 299]),
    gap: null,
  })
})

it('keeps the error of the latest side when an older linked page arrives', async () => {
  keepGapUnread()
  const server = failFirstLatestPage(
    conversationServer({ engine: 'claude', own: [299], olderLength: 20 }),
  )
  await renderLatestOwnMessage(
    server.respond,
    'fixture-message-60',
    'fixture-message-60',
  )
  await waitForState(() => alertText() !== null)

  loadOlderMessages()
  await waitForState(() => renderedMessageIds().includes('fixture-message-20'))

  const actual = () => ({ ids: renderedMessageIds(), alert: alertText() })
  expect(actual()).toEqual({
    ids: fixtureMessageIds([20, 80]),
    alert: 'fixture_failure',
  })
})

it.each([
  { place: 'the linked page', linked: 185, first: 145 },
  { place: 'the linked message', linked: 250, first: 180 },
])(
  'shows rows once when the latest side loads into $place after failing',
  async ({ linked, first }) => {
    keepGapUnread()
    const server = failFirstLatestPage(
      conversationServer({
        engine: 'claude',
        own: [299],
        olderLength: 20,
        latestOlderLength: 20,
      }),
    )
    const linkedId = `fixture-message-${String(linked)}`
    await renderLatestOwnMessage(server.respond, linkedId, linkedId)

    await server.release()
    await waitForState(() =>
      renderedMessageIds().includes('fixture-message-299'),
    )
    loadOlderMessages()
    await waitForState(() =>
      renderedMessageIds().includes(`fixture-message-${String(first)}`),
    )

    expect(loadedMessages()).toEqual({
      ids: fixtureMessageIds([first, 299]),
      gap: null,
    })
  },
)

it('reads on past a page of the gap that holds only rows equal to the latest ones', async () => {
  keepGapUnread()
  const server = conversationServer({
    engine: 'claude',
    own: [304],
    latestLength: 305,
    aroundLength: 305,
    // Ends the first page of the gap early.
    pagesLength: 150,
    rows: Object.fromEntries(
      Array.from({ length: 198 }, (_, offset) => [106 + offset, untimedRow]),
    ),
  })
  const reads: (string | null)[] = []
  await renderLatestOwnMessage(
    (url) => {
      if (!isGapRead(url)) return server(url)
      reads.push(new URL(url, window.location.origin).searchParams.get('from'))
      return reads.length === 1
        ? server(url)
        : new Promise<Response>(() => undefined)
    },
    'fixture-message-85',
    'fixture-message-304',
  )
  await waitForState(() =>
    highlightedMessageIds().includes('fixture-message-85'),
  )

  scrollMessageGapIntoView()
  await waitForState(() => loadedMessages().gap === '55 messages not loaded')
  scrollMessageGapIntoView()
  await waitForState(() => reads.length === 2)

  // The linked page counts from position 65.
  expect(reads).toEqual(['41', '85'])
})

it('keeps the message between equal rows that do not overlap', async () => {
  keepGapUnread()
  // The conversation grew by two messages between the pages, so that counting
  // from the end puts the row at 207 where the one at 205 stands.
  await renderLatestOwnMessage(
    conversationServer({
      engine: 'claude',
      own: [306],
      latestLength: 307,
      aroundLength: 305,
      pagesLength: 307,
      rows: { 205: untimedRow, 207: untimedRow },
    }),
    'fixture-message-185',
    'fixture-message-306',
  )
  await waitForState(() =>
    highlightedMessageIds().includes('fixture-message-185'),
  )
  const state = () => ({
    ...loadedMessages(),
    rows: container.querySelectorAll('.chat-event').length,
  })
  const before = state()

  await readGapToEnd()

  const actual = () => ({ before, after: state() })
  expect(actual()).toEqual({
    before: {
      ids: fixtureMessageIds([165, 204], [208, 306]),
      gap: '1 message not loaded',
      rows: 1,
    },
    after: {
      ids: fixtureMessageIds([165, 204], [206, 206], [208, 306]),
      gap: null,
      rows: 2,
    },
  })
})

it.each([
  {
    rows: 'identical rows without a timestamp',
    message: {
      type: 'narration',
      text: 'Checking the fixture.',
    } satisfies ChatItem,
    positions: [80, 200],
    selector: '.chat-narration-message',
    ids: fixtureMessageIds([40, 79], [201, 299]),
  },
  {
    rows: 'two reports of a subagent with the same text',
    message: {
      type: 'subagent_report',
      agent_id: 'fixture-agent-id',
      agent_name: 'general-purpose',
      text: 'The fictional task is complete.',
    } satisfies ChatItem,
    positions: [80, 200],
    selector: '.chat-tool-summary',
    ids: fixtureMessageIds([40, 79], [201, 299]),
  },
  {
    rows: 'a row that the latest messages hold twice',
    message: timestampedRow,
    positions: [80, 200, 210],
    selector: '.chat-narration-message',
    ids: fixtureMessageIds([40, 79], [201, 209], [211, 299]),
  },
])(
  'keeps the unread messages between $rows',
  async ({ message, positions, selector, ids }) => {
    keepGapUnread()
    await renderLatestOwnMessage(
      conversationServer({
        engine: 'claude',
        own: [299],
        rows: Object.fromEntries(
          positions.map((position) => [position, message]),
        ),
      }),
      'fixture-message-60',
      'fixture-message-299',
    )
    await waitForState(() =>
      highlightedMessageIds().includes('fixture-message-60'),
    )

    const actual = () => ({
      ...loadedMessages(),
      rows: container.querySelectorAll(selector).length,
    })
    // The linked page ends with the row at 80, which is left to the gap.
    expect(actual()).toEqual({
      ids,
      gap: '120 messages not loaded',
      rows: positions.length - 1,
    })
  },
)

it('keeps an opened tool summary open when the gap brings an identical one', async () => {
  keepGapUnread()
  await renderLatestOwnMessage(
    conversationServer({
      engine: 'claude',
      own: [299],
      pagesLength: 300,
      toolSummaries: [170, 250],
    }),
    'fixture-message-145',
    'fixture-message-299',
  )
  await waitForState(() =>
    highlightedMessageIds().includes('fixture-message-145'),
  )
  await act(async () =>
    userEvent.click(
      requireElement(
        container.querySelector<HTMLElement>('.chat-tool-summary summary'),
      ),
    ),
  )
  await waitForState(
    () => container.querySelector('.chat-tool-summary-collapse') !== null,
  )

  await readGapToEnd()

  const openStates = () =>
    Array.from(
      container.querySelectorAll<HTMLDetailsElement>('.chat-tool-summary'),
      (summary) => summary.open,
    )
  expect(openStates()).toEqual([false, true])
})

it.each([
  {
    opener: 'a link',
    linkedMessageId: 'fixture-own-10',
    notice: 'Could not open the linked message. Reopen the link to retry.',
  },
  {
    opener: 'Alt-ArrowUp',
    linkedMessageId: undefined,
    notice: 'Request failed (500)',
  },
])(
  'opens an own message on Alt-ArrowUp after $opener failed to open one',
  async ({ linkedMessageId, notice }) => {
    let failures = 1
    await renderLatestOwnMessage((url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList([10])))
      }
      if (url.includes('around=fixture-own-10')) {
        if (failures > 0) {
          failures -= 1
          return Promise.resolve(jsonResponse({}, 500))
        }
        return Promise.resolve(
          jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
        )
      }
      return undefined
    }, linkedMessageId)
    if (linkedMessageId === undefined) {
      dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    }
    await waitForState(() => alertText() === notice)
    // Long enough for the refresh that follows a dropped jump.
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 50))
    })
    const failed = alertText()

    dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    await waitForState(
      () =>
        highlightedMessageIds().includes('fixture-own-10') &&
        alertText() === null,
    )

    const actual = () => ({
      failed,
      highlighted: highlightedMessageIds(),
      alert: alertText(),
    })
    expect(actual()).toEqual({
      failed: notice,
      highlighted: ['fixture-own-10'],
      alert: null,
    })
  },
)

// Opens the window around an own message, then asks for an earlier one whose
// lookup fails once.
async function failOwnMessageJumpFromWindow({
  latestFails = false,
  epochReset = false,
  refreshQueued = false,
  holdQueuedRefresh = false,
}) {
  const lookup = deferredResponse()
  const queuedRefresh = deferredResponse()
  let holding = false
  let asked = false
  let failing = false
  keepGapUnread()
  await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) {
      return Promise.resolve(jsonResponse(ownMessageList([3, 10])))
    }
    if (url.includes('around=fixture-own-10')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
      )
    }
    if (url.includes('around=fixture-own-3')) {
      if (asked) {
        return Promise.resolve(
          jsonResponse(ownMessagePage(3, 'The first message.', 1, 96)),
        )
      }
      asked = true
      failing = true
      return lookup.response
    }
    if (url.includes('around=fixture-own-50')) {
      return Promise.resolve(jsonResponse({}, 500))
    }
    if (!failing || !url.includes('/messages?from=')) return undefined
    if (holding) {
      holding = false
      return queuedRefresh.response
    }
    if (latestFails) return Promise.resolve(jsonResponse({}, 500))
    if (!epochReset) return undefined
    return Promise.resolve(
      jsonResponse(
        messagesResponse(
          [{ type: 'user', id: 'fixture-rewound', text: 'Rewound.' }],
          [],
          {
            start: 0,
            total: 1,
            epoch: 'fixture-rewound-epoch',
            // Reported to the request that still carries the old epoch.
            epochReset: url.includes(`epoch=${unloadedOwnEpoch}`),
          },
        ),
      ),
    )
  })
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => asked)
  // A position away from both ends, so that no page is read and nothing
  // follows the latest side.
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  mockScrollDimensions(scroll, 5000, 900)
  scrollToPosition(scroll, 400)
  if (refreshQueued) renderPaneWithLink(undefined, 1)
  holding = holdQueuedRefresh
  await lookup.resolve({}, 500)
  // Long enough for the refreshes that follow a dropped jump.
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 50))
  })

  return {
    view: () => ({
      ...loadedMessages(),
      scrollTop: scroll.scrollTop,
      alert: alertText(),
    }),
    finishQueuedRefresh: () =>
      queuedRefresh.resolve(ownMessagePage(100, 'The latest message.', 0, 0)),
    recover: () => {
      failing = false
    },
  }
}

it.each([
  { failed: 'the lookup', latestFails: false, refreshQueued: false },
  {
    failed: 'the lookup and the latest side',
    latestFails: true,
    refreshQueued: false,
  },
  {
    failed: 'the lookup, with a refresh queued',
    latestFails: false,
    refreshQueued: true,
  },
  {
    failed: 'the lookup and the latest side, with a refresh queued',
    latestFails: true,
    refreshQueued: true,
  },
])(
  'stays where it was read when a jump fails: $failed',
  async ({ latestFails, refreshQueued }) => {
    const { view, recover } = await failOwnMessageJumpFromWindow({
      latestFails,
      refreshQueued,
    })
    const failed = view()
    recover()

    dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    await waitForState(
      () =>
        highlightedMessageIds().includes('fixture-own-3') &&
        alertText() === null,
    )

    const actual = () => ({
      failed,
      highlighted: highlightedMessageIds(),
      alert: alertText(),
    })
    expect(actual()).toEqual({
      failed: {
        ids: ['fixture-own-10', 'fixture-reply-11', 'fixture-own-100'],
        gap: '88 messages not loaded',
        scrollTop: 400,
        alert: 'Request failed (500)',
      },
      highlighted: ['fixture-own-3'],
      alert: null,
    })
  },
)

it('shows only the latest side when a jump fails on a rewound conversation', async () => {
  await failOwnMessageJumpFromWindow({ epochReset: true })

  const actual = () => ({ ...loadedMessages(), alert: alertText() })
  expect(actual()).toEqual({
    ids: ['fixture-rewound'],
    gap: null,
    alert: 'Request failed (500)',
  })
})

it('reports a link that fails to open while a failed jump is refreshing', async () => {
  const { finishQueuedRefresh } = await failOwnMessageJumpFromWindow({
    refreshQueued: true,
    holdQueuedRefresh: true,
  })
  renderPaneWithLink('fixture-own-50', 1)
  await finishQueuedRefresh()
  // Long enough for the refresh that opens the link.
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 50))
  })

  expect(alertText()).toEqual(
    'Could not open the linked message. Reopen the link to retry.',
  )
})

it('opens an own message again after reading on has dropped it', async () => {
  const total = { total: 1001, epoch: unloadedOwnEpoch }
  let gapRead = false
  const { aroundRequests } = await renderLatestOwnMessage(
    (url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList([10], 1000)))
      }
      if (url.includes('around=fixture-own-10')) {
        return Promise.resolve(
          jsonResponse({
            ...messagesResponse(
              [{ type: 'user', id: 'fixture-own-10', text: 'An early one.' }],
              [],
              { start: 10, ...total },
            ),
            newerCount: 990,
          }),
        )
      }
      // More than the gap and the window hold, so the window drops its start.
      // Once only: scrolling to the reopened message reads the gap again,
      // which would drop it again.
      if (url.includes('from=11&limit=') && !gapRead) {
        gapRead = true
        return Promise.resolve(
          jsonResponse(
            messagesResponse(
              Array.from({ length: 600 }, (_, offset) => ({
                type: 'assistant' as const,
                id: `fixture-gap-${String(11 + offset)}`,
                text: 'A reply.',
              })),
              [],
              { start: 11, ...total },
            ),
          ),
        )
      }
      if (url.includes('&limit=')) return undefined
      if (url.includes('/messages?')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(
              [{ type: 'user', id: 'fixture-own-1000', text: 'The latest.' }],
              [],
              { start: 1000, ...total },
            ),
          ),
        )
      }
      return undefined
    },
    undefined,
    'fixture-own-1000',
  )
  const ownMessage = (id: string) =>
    container.querySelector<HTMLElement>(`[data-message-id="${id}"]`)

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))
  scrollMessageGapIntoView()
  await waitForState(() => ownMessage('fixture-own-10') === null)
  mockConversationMessageBounds(
    requireElement(
      container.querySelector<HTMLElement>('.conversation-scroll'),
    ),
    [
      requireElement(
        container.querySelector<HTMLElement>('.conversation-message-gap'),
      ),
      requireElement(ownMessage('fixture-own-1000')),
    ],
    [
      { top: 150, height: 50 },
      { top: 500, height: 30 },
    ],
  )

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))

  const actual = () => ({
    highlighted: highlightedMessageIds(),
    aroundRequests: aroundRequests(),
  })
  expect(actual()).toEqual({
    highlighted: ['fixture-own-10'],
    aroundRequests: [
      '/api/sessions/sample-session/messages?around=fixture-own-10',
      '/api/sessions/sample-session/messages?around=fixture-own-10',
    ],
  })
})

it.each([
  {
    name: 'from the latest side, past the gap',
    key: 'ArrowUp',
    gap: { top: 150, height: 50 },
    latest: { top: 200, height: 30 },
  },
  {
    name: 'up, with only the gap on screen',
    key: 'ArrowUp',
    gap: { top: 200, height: 50 },
    latest: { top: 500, height: 30 },
  },
  {
    name: 'down, with only the gap on screen',
    key: 'ArrowDown',
    gap: { top: 200, height: 50 },
    latest: { top: 500, height: 30 },
  },
])(
  'does not skip an own message inside the gap: $name',
  async ({ key, gap, latest }) => {
    const { ownMessageRequests } = await renderLatestOwnMessage((url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList([10, 60])))
      }
      if (url.includes('around=fixture-own-10')) {
        return Promise.resolve(
          jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
        )
      }
      if (url.includes('around=fixture-own-60')) {
        return Promise.resolve(
          jsonResponse(ownMessagePage(60, 'A middle message.', 1, 39)),
        )
      }
      return undefined
    }, 'fixture-own-10')
    await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))
    mockConversationMessageBounds(
      requireElement(
        container.querySelector<HTMLElement>('.conversation-scroll'),
      ),
      [
        '[data-message-id="fixture-own-10"]',
        '.conversation-message-gap',
        '[data-message-id="fixture-own-100"]',
      ].map((selector) =>
        requireElement(container.querySelector<HTMLElement>(selector)),
      ),
      [{ top: 40, height: 30 }, gap, latest],
    )

    dispatchKeyInAct(window, key, { altKey: true })
    await waitForState(() => highlightedMessageIds().includes('fixture-own-60'))

    const actual = () => ({
      highlighted: highlightedMessageIds(),
      ownMessageRequests: ownMessageRequests(),
    })
    expect(actual()).toEqual({
      highlighted: ['fixture-own-60'],
      ownMessageRequests: [ownMessageListUrl],
    })
  },
)

const thirdMessagePage = ownMessagePage(3, 'The first message.', 1, 96)

it.each([
  { waitingFor: 'the window of a jump', linkedMessageId: undefined },
  { waitingFor: 'the window of a link', linkedMessageId: 'fixture-own-3' },
])(
  'keeps Back to latest when pressed while waiting for $waitingFor',
  async ({ linkedMessageId }) => {
    const late = deferredResponse()
    let asked = false
    await renderLatestOwnMessage((url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList([3, 10])))
      }
      if (url.includes('around=fixture-own-3')) {
        asked = true
        return late.response
      }
      if (url.includes('around=fixture-own-10')) {
        return Promise.resolve(
          jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
        )
      }
      return undefined
    })
    dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))
    if (linkedMessageId === undefined) {
      dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    } else {
      renderPaneWithLink(linkedMessageId)
    }
    await waitForState(() => asked)

    await clickBackToLatest()
    await late.resolve(thirdMessagePage)

    const actual = () => ({
      messages: renderedMessageIds(),
      alert: alertText(),
    })
    expect(actual()).toEqual({ messages: ['fixture-own-100'], alert: null })
  },
)

// Back to latest shows only away from the bottom, and these conversations are
// too short to scroll. Without the scroll event the pane keeps following the
// latest and moves back down on any resize.
async function clickBackToLatest() {
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  mockScrollDimensions(scroll, 1000, 100)
  // Not near the top, where scrolling loads older messages.
  scrollToPosition(scroll, 500)
  await act(async () =>
    userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '.conversation-back-to-latest',
        ),
      ),
    ),
  )
}

it('keeps Back to latest when pressed while waiting for the list of own messages', async () => {
  const list = deferredResponse()
  await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) return list.response
    if (url.includes('around=fixture-own-3')) {
      return Promise.resolve(jsonResponse(thirdMessagePage))
    }
    return undefined
  }, 'fixture-own-3')
  await waitForState(() => highlightedMessageIds().includes('fixture-own-3'))
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })

  await clickBackToLatest()
  await list.resolve(ownMessageList([3, 10]))

  const actual = () => ({
    messages: renderedMessageIds(),
    alert: alertText(),
  })
  expect(actual()).toEqual({ messages: ['fixture-own-100'], alert: null })
})

it.each([
  { target: 'another message', own: [1, 3, 10], slow: 3, next: 10 },
  { target: 'the same message', own: [1, 10], slow: 10, next: 10 },
])(
  'moves to $target although the window given up on fails to load',
  async ({ own, slow, next }) => {
    const late = deferredResponse()
    let slowAsked = false
    await renderLatestOwnMessage((url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList(own)))
      }
      if (url.includes(`around=fixture-own-${String(slow)}`) && !slowAsked) {
        slowAsked = true
        return late.response
      }
      for (const start of [1, 3, 10]) {
        if (url.endsWith(`around=fixture-own-${String(start)}`)) {
          return Promise.resolve(
            jsonResponse(ownMessagePage(start, 'The target.', 1, 99 - start)),
          )
        }
      }
      return undefined
    }, 'fixture-own-1')
    await waitForState(() => highlightedMessageIds().includes('fixture-own-1'))
    dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
    await waitForState(() => slowAsked)
    await clickBackToLatest()
    dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    // The new jump has to be set before the old window fails.
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 20))
    })

    await late.resolve({}, 500)
    const id = `fixture-own-${String(next)}`
    await waitForState(() => highlightedMessageIds().includes(id))

    const actual = () => ({
      highlighted: highlightedMessageIds(),
      alert: alertText(),
    })
    expect(actual()).toEqual({ highlighted: [id], alert: null })
  },
)

function loadingPlaceholders() {
  return container.querySelectorAll(
    '[role="status"][aria-label="Loading your message"]',
  ).length
}

// Counts the placeholders put on the page until stopped, to catch one that
// blinks.
function countAddedPlaceholders() {
  let added = 0
  const observer = new MutationObserver((records) => {
    for (const record of records) {
      for (const node of record.addedNodes) {
        if (
          node instanceof Element &&
          node.matches('[aria-label="Loading your message"]')
        ) {
          added += 1
        }
      }
    }
  })
  observer.observe(container, { childList: true, subtree: true })
  return () => {
    observer.disconnect()
    return added
  }
}

it('keeps one placeholder until the message of a second Alt-ArrowUp has opened', async () => {
  const middle = deferredResponse()
  const early = deferredResponse()
  const { aroundRequests } = await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) {
      return Promise.resolve(jsonResponse(ownMessageList([10, 60])))
    }
    if (url.includes('around=fixture-own-60')) return middle.response
    if (url.includes('around=fixture-own-10')) return early.response
    return undefined
  })
  const stopCounting = countAddedPlaceholders()

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => aroundRequests().length === 1)
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => aroundRequests().length === 2)
  await middle.resolve(ownMessagePage(60, 'A middle message.', 1, 39))
  const afterMiddle = {
    messages: renderedMessageIds(),
    placeholders: loadingPlaceholders(),
  }
  await early.resolve(ownMessagePage(10, 'An early message.', 1, 89))
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))
  const added = stopCounting()

  const actual = () => ({
    afterMiddle,
    highlighted: highlightedMessageIds(),
    placeholders: loadingPlaceholders(),
    added,
  })
  expect(actual()).toEqual({
    afterMiddle: { messages: ['fixture-own-100'], placeholders: 1 },
    highlighted: ['fixture-own-10'],
    placeholders: 0,
    added: 1,
  })
})

it('stays at the latest after Alt-ArrowDown gives up opening your last message', async () => {
  const opened = deferredResponse()
  const { aroundRequests } = await renderLatestOwnMessage(
    (url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList([10, 60])))
      }
      if (url.includes('around=fixture-own-60')) return opened.response
      // None of your messages is among the latest ones.
      if (url.includes('/messages?') && !url.includes('&limit=')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(
              [{ type: 'assistant', id: 'fixture-reply-100', text: 'Done.' }],
              [],
              { start: 100, total: 101, epoch: unloadedOwnEpoch },
            ),
          ),
        )
      }
      return undefined
    },
    undefined,
    'fixture-reply-100',
  )

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => aroundRequests().length === 1)
  const opening = loadingPlaceholders()
  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  const givenUp = loadingPlaceholders()
  await opened.resolve(ownMessagePage(60, 'A middle message.', 1, 39))

  const actual = () => ({
    opening,
    givenUp,
    messages: renderedMessageIds(),
    highlighted: highlightedMessageIds(),
  })
  expect(actual()).toEqual({
    opening: 1,
    givenUp: 0,
    messages: ['fixture-reply-100'],
    highlighted: [],
  })
})

it('keeps one placeholder from Alt-ArrowUp until the message has opened', async () => {
  const list = deferredResponse()
  const lookup = deferredResponse()
  let asked = false
  await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) return list.response
    if (url.includes('around=fixture-own-60')) {
      asked = true
      return lookup.response
    }
    return undefined
  })
  const stopCounting = countAddedPlaceholders()

  const before = loadingPlaceholders()
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  const waitingForList = loadingPlaceholders()
  await list.resolve(ownMessageList([10, 60]))
  await waitForState(() => asked)
  const opening = loadingPlaceholders()
  await lookup.resolve(ownMessagePage(60, 'A middle message.', 1, 39))
  await waitForState(() => highlightedMessageIds().includes('fixture-own-60'))
  const opened = loadingPlaceholders()
  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  const movedToLoaded = loadingPlaceholders()
  const added = stopCounting()

  const actual = () => ({
    before,
    waitingForList,
    opening,
    opened,
    movedToLoaded,
    added,
  })
  expect(actual()).toEqual({
    before: 0,
    waitingForList: 1,
    opening: 1,
    opened: 0,
    movedToLoaded: 0,
    added: 1,
  })
})

it.each([
  { waitingFor: 'list', ending: 'the list fails to load' },
  { waitingFor: 'message', ending: 'the message fails to open' },
  { waitingFor: 'list', ending: 'Back to latest is pressed' },
  { waitingFor: 'message', ending: 'Back to latest is pressed' },
  { waitingFor: 'list', ending: 'a link opens' },
  { waitingFor: 'message', ending: 'a link opens' },
])(
  'removes the placeholder when $ending while waiting for the $waitingFor',
  async ({ waitingFor, ending }) => {
    const list = deferredResponse()
    const lookup = deferredResponse()
    let asked = false
    await renderLatestOwnMessage((url) => {
      if (url.includes('/own-messages?')) return list.response
      if (url.includes('around=fixture-own-60')) {
        asked = true
        return lookup.response
      }
      if (url.includes('around=')) {
        return new Promise<Response>(() => undefined)
      }
      return undefined
    })
    dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    if (waitingFor === 'message') {
      await list.resolve(ownMessageList([10, 60]))
      await waitForState(() => asked)
    }
    const waiting = loadingPlaceholders()

    if (ending === 'Back to latest is pressed') {
      await clickBackToLatest()
    } else if (ending === 'a link opens') {
      renderPaneWithLink('fixture-own-3')
    } else if (waitingFor === 'list') {
      await list.resolve({}, 500)
    } else {
      await lookup.resolve({}, 500)
    }
    await waitForState(() => loadingPlaceholders() === 0)

    const actual = () => ({ waiting, ended: loadingPlaceholders() })
    expect(actual()).toEqual({ waiting: 1, ended: 0 })
  },
)

it('takes Alt-ArrowUp again after Back to latest gave up the wait for the list', async () => {
  const list = deferredResponse()
  await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) return list.response
    if (url.includes('around=fixture-own-60')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(60, 'A middle message.', 1, 39)),
      )
    }
    return undefined
  })
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await clickBackToLatest()

  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  const waiting = loadingPlaceholders()
  await list.resolve(ownMessageList([10, 60]))
  await waitForState(() => highlightedMessageIds().includes('fixture-own-60'))

  const actual = () => ({ waiting, highlighted: highlightedMessageIds() })
  expect(actual()).toEqual({
    waiting: 1,
    highlighted: ['fixture-own-60'],
  })
})

it('drops the answer to Alt-ArrowUp while a link is opening', async () => {
  const list = deferredResponse()
  const linkedWindow = deferredResponse()
  const { aroundRequests } = await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) return list.response
    if (url.includes('around=fixture-own-3')) return linkedWindow.response
    return undefined
  })
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  renderPaneWithLink('fixture-own-3')

  await list.resolve(ownMessageList([3, 10]))
  await linkedWindow.resolve(ownMessagePage(3, 'The first message.', 1, 96))
  await waitForState(() => highlightedMessageIds().includes('fixture-own-3'))

  const actual = () => ({
    highlighted: highlightedMessageIds(),
    aroundRequests: aroundRequests(),
  })
  expect(actual()).toEqual({
    highlighted: ['fixture-own-3'],
    aroundRequests: [
      '/api/sessions/sample-session/messages?around=fixture-own-3',
    ],
  })
})

it('moves to a queued message past the gap that the list does not hold', async () => {
  const { ownMessageRequests } = await renderLatestOwnMessage(
    (url) => {
      if (url.includes('/own-messages?')) {
        return Promise.resolve(jsonResponse(ownMessageList([10])))
      }
      if (url.includes('around=fixture-own-10')) {
        return Promise.resolve(
          jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
        )
      }
      if (url.includes('/messages?') && !url.includes('&limit=')) {
        return Promise.resolve(
          jsonResponse(
            messagesResponse(
              [
                {
                  type: 'assistant',
                  id: 'fixture-reply-100',
                  text: 'The latest reply.',
                },
                {
                  type: 'queued_user',
                  content: [{ type: 'text', text: 'A queued message.' }],
                },
              ],
              [],
              // The server counts the queued message in the total.
              { start: 100, total: 102, epoch: unloadedOwnEpoch },
            ),
          ),
        )
      }
      return undefined
    },
    undefined,
    'fixture-reply-100',
  )
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))
  const movedTexts = () =>
    Array.from(
      container.querySelectorAll(
        '[data-own-message-highlighted="true"] .markdown-message',
      ),
      (element) => element.textContent,
    )

  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  await waitForState(() => movedTexts().length > 0)

  const actual = () => ({
    movedTexts: movedTexts(),
    ownMessageRequests: ownMessageRequests(),
  })
  expect(actual()).toEqual({
    movedTexts: ['A queued message.'],
    ownMessageRequests: [ownMessageListUrl],
  })
})

it('stays put on Alt-ArrowUp when no earlier own message exists', async () => {
  const { ownMessageRequests } = await renderLatestOwnMessage((url) =>
    url.includes('/own-messages?')
      ? Promise.resolve(jsonResponse(ownMessageList([])))
      : undefined,
  )
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')

  await act(async () => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowUp', altKey: true }),
    )
    await new Promise((resolve) => window.setTimeout(resolve, 10))
  })

  const actual = () => ({
    messages: renderedMessageIds(),
    ownMessageRequests: ownMessageRequests(),
    scrollTargets: scrollIntoView.mock.contexts,
  })
  expect(actual()).toEqual({
    messages: ['fixture-own-100'],
    ownMessageRequests: [ownMessageListUrl],
    scrollTargets: [],
  })
})

function renderCachedPane({
  refreshKey = 0,
  open = true,
  isMobile = false,
} = {}) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <SessionOperationProvider>
          {open ? (
            <ConversationPane
              session={session}
              refreshKey={refreshKey}
              sessionTreeRefreshKey={0}
              isMobile={isMobile}
              onSelectSession={() => undefined}
            />
          ) : null}
        </SessionOperationProvider>
      </SessionConversationCacheProvider>,
    )
  })
}

function stubConversation(
  respond: (url: string) => Promise<Response> | undefined,
) {
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    const response = respond(url)
    if (response !== undefined) return response
    if (url.includes('&limit=')) return new Promise<Response>(() => undefined)
    return Promise.resolve(
      jsonResponse(url.endsWith('/actions') ? actions : {}),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  vi.stubGlobal('IntersectionObserver', undefined)
  return () =>
    fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.includes('/own-messages'))
}

async function settle() {
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 50))
  })
}

it.each([
  { engine: 'claude' as const, query: 'before=0&epoch=latest-200' },
  { engine: 'codex' as const, query: 'before=200' },
])(
  'asks for the list of own messages of a $engine session once while the conversation is only extended',
  async ({ engine, query }) => {
    const conversation = {
      engine,
      own: [10, 150, 299],
      latestLength: 300,
      latestOlderLength: 100,
    }
    const ownMessageRequests = stubConversation(
      conversationServer(conversation),
    )
    renderCachedPane()
    await waitForMessagePage(() => true, 'fixture-message-299')
    await settle()

    conversation.latestLength = 310
    renderCachedPane({ refreshKey: 1 })
    await waitForMessagePage(() => true, 'fixture-message-309')
    act(() => {
      container
        .querySelector<HTMLButtonElement>('.conversation-load-older')
        ?.click()
    })
    await waitForState(() =>
      renderedMessageIds().includes('fixture-message-100'),
    )
    renderCachedPane({ open: false })
    renderCachedPane()
    await waitForState(() =>
      renderedMessageIds().includes('fixture-message-309'),
    )
    await settle()

    expect(ownMessageRequests()).toEqual([
      `/api/sessions/sample-session/own-messages?${query}`,
    ])
  },
)

it.each([{ engine: 'claude' as const }, { engine: 'codex' as const }])(
  'neither skips nor repeats own messages of a $engine session after an older page',
  async ({ engine }) => {
    const ownMessageRequests = stubConversation(
      conversationServer({
        engine,
        own: [10, 150, 299],
        latestOlderLength: 100,
      }),
    )
    renderCachedPane()
    await waitForMessagePage(() => true, 'fixture-message-299')
    await settle()
    loadOlderMessages()
    await waitForState(() =>
      renderedMessageIds().includes('fixture-message-100'),
    )

    const movedTo = await walkOwnMessages()

    const actual = () => ({ movedTo, requests: ownMessageRequests().length })
    expect(actual()).toEqual({
      movedTo: [299, 150, 10, 150, 299].map(
        (position) => `fixture-message-${String(position)}`,
      ),
      requests: 1,
    })
  },
)

it.each([
  { engine: 'claude' as const, query: 'before=0&epoch=latest-200' },
  { engine: 'codex' as const, query: 'before=200' },
])(
  'neither skips nor repeats own messages of a $engine session after old ones are dropped',
  async ({ engine, query }) => {
    const conversation = {
      engine,
      own: [50, 150, 299],
      latestLength: 300,
      latestOlderLength: 100,
      aroundLength: 301,
    }
    const ownMessageRequests = stubConversation(
      conversationServer(conversation),
    )
    renderCachedPane()
    await waitForMessagePage(() => true, 'fixture-message-299')
    await settle()
    for (const first of [100, 0]) {
      loadOlderMessages()
      await waitForState(() =>
        renderedMessageIds().includes(`fixture-message-${String(first)}`),
      )
    }

    // One more message than the pane holds makes it drop the oldest ones.
    conversation.latestLength = 301
    renderCachedPane({ refreshKey: 1 })
    await waitForState(() => {
      const ids = renderedMessageIds()
      return (
        ids.includes('fixture-message-300') &&
        !ids.includes('fixture-message-100')
      )
    })

    const movedTo = await walkOwnMessages()

    const actual = () => ({ movedTo, requests: ownMessageRequests() })
    expect(actual()).toEqual({
      movedTo: [299, 150, 50, 150, 299].map(
        (position) => `fixture-message-${String(position)}`,
      ),
      requests: [`/api/sessions/sample-session/own-messages?${query}`],
    })
  },
)

it('does not ask for the list of own messages of a conversation loaded from its start', async () => {
  const ownMessageRequests = stubConversation((url) =>
    url.includes('/messages?')
      ? Promise.resolve(
          jsonResponse(ownMessagePage(0, 'The only message.', 0, 0)),
        )
      : undefined,
  )
  renderCachedPane()
  await waitForMessagePage(() => true, 'fixture-own-0')
  await settle()

  expect(ownMessageRequests()).toEqual([])
})

it('asks for the list of own messages again after the conversation is replaced', async () => {
  const { ownMessageRequests } = await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) {
      return Promise.resolve(jsonResponse(ownMessageList([10])))
    }
    if (url.includes('/messages?from=')) {
      return Promise.resolve(
        jsonResponse({
          ...ownMessagePage(100, 'The replaced message.', 0, 0),
          epoch: 'fixture-reset-epoch',
          epochReset: true,
        }),
      )
    }
    return undefined
  })
  await settle()

  renderPaneWithLink(undefined, 1)
  await waitForState(() => ownMessageRequests().length === 2)

  expect(ownMessageRequests()).toEqual([
    ownMessageListUrl,
    '/api/sessions/sample-session/own-messages?before=100&epoch=fixture-reset-epoch',
  ])
})

it('moves once the list of own messages arrives after the key press', async () => {
  const list = deferredResponse()
  const { ownMessageRequests } = await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) return list.response
    if (url.includes('around=fixture-own-10')) {
      return Promise.resolve(
        jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
      )
    }
    return undefined
  })
  const pressed = [
    dispatchKeyInAct(window, 'ArrowUp', { altKey: true }),
    dispatchKeyInAct(window, 'ArrowUp', { altKey: true }),
  ]
  const whileWaiting = highlightedMessageIds()

  await list.resolve(ownMessageList([10]))
  await waitForState(() => highlightedMessageIds().includes('fixture-own-10'))

  const actual = () => ({
    prevented: pressed.map((event) => event.defaultPrevented),
    whileWaiting,
    highlighted: highlightedMessageIds(),
    ownMessageRequests: ownMessageRequests(),
  })
  expect(actual()).toEqual({
    prevented: [true, true],
    whileWaiting: [],
    highlighted: ['fixture-own-10'],
    ownMessageRequests: [ownMessageListUrl],
  })
})

it('moves among the loaded own messages before the list arrives', async () => {
  await renderLatestOwnMessage((url) => {
    if (url.includes('/own-messages?')) {
      return new Promise<Response>(() => undefined)
    }
    if (url.includes('/messages?') && !url.includes('&limit=')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(
            [
              { type: 'user', id: 'fixture-own-99', text: 'The one before.' },
              { type: 'user', id: 'fixture-own-100', text: 'The latest.' },
            ],
            [],
            { start: 99, total: 101, epoch: unloadedOwnEpoch },
          ),
        ),
      )
    }
    return undefined
  })

  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })

  expect(renderedMessageIds('[data-own-message-highlighted="true"]')).toEqual([
    'fixture-own-100',
  ])
})

it.each([
  {
    name: 'moves',
    status: 200,
    expected: { highlighted: ['fixture-own-10'], alert: null },
  },
  {
    name: 'shows the error',
    status: 500,
    expected: { highlighted: [], alert: 'Request failed (500)' },
  },
])(
  'asks again on Alt-ArrowUp after the list failed to load and $name',
  async ({ status, expected }) => {
    let requests = 0
    const { ownMessageRequests } = await renderLatestOwnMessage((url) => {
      if (url.includes('/own-messages?')) {
        requests += 1
        return Promise.resolve(
          jsonResponse(ownMessageList([10]), requests === 1 ? 500 : status),
        )
      }
      if (url.includes('around=fixture-own-10')) {
        return Promise.resolve(
          jsonResponse(ownMessagePage(10, 'An early message.', 1, 89)),
        )
      }
      return undefined
    })
    await settle()
    const alertAtOpen = alertText()

    dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
    await waitForState(
      () => highlightedMessageIds().length > 0 || alertText() !== null,
    )

    const actual = () => ({
      alertAtOpen,
      highlighted: highlightedMessageIds(),
      alert: alertText(),
      requests: ownMessageRequests().length,
    })
    expect(actual()).toEqual({ alertAtOpen: null, ...expected, requests: 2 })
  },
)

it('finds the gap of a linked window when the conversation has grown since', async () => {
  // The window counts from another message than the latest side, and the ten
  // messages that came in between put the estimate of its start off.
  const { aroundRequests } = await renderLatestOwnMessage(
    conversationServer({
      engine: 'claude',
      own: [60, 75, 90, 299],
      aroundLength: 310,
    }),
    'fixture-message-60',
    'fixture-message-299',
  )
  await waitForState(() =>
    highlightedMessageIds().includes('fixture-message-60'),
  )
  mockConversationMessageBounds(
    requireElement(
      container.querySelector<HTMLElement>('.conversation-scroll'),
    ),
    [
      '[data-message-id="fixture-message-60"]',
      '[data-message-id="fixture-message-75"]',
      '.conversation-message-gap',
      '[data-message-id="fixture-message-299"]',
    ].map((selector) =>
      requireElement(container.querySelector<HTMLElement>(selector)),
    ),
    [
      { top: 0, height: 30 },
      { top: 40, height: 30 },
      { top: 200, height: 50 },
      { top: 500, height: 30 },
    ],
  )

  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  await waitForState(() =>
    highlightedMessageIds().includes('fixture-message-90'),
  )

  const actual = () => ({
    opened: highlightedMessageIds(),
    scrolledTo: renderedMessageIds('[data-own-message-highlighted="true"]'),
    aroundRequests: aroundRequests(),
  })
  expect(actual()).toEqual({
    opened: ['fixture-message-90'],
    scrolledTo: [],
    aroundRequests: [
      '/api/sessions/sample-session/messages?around=fixture-message-60',
      '/api/sessions/sample-session/messages?around=fixture-message-90',
    ],
  })
})

it('moves on from an own message that shares the screen with the previous one', () => {
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [
      { type: 'user', text: 'First message.' },
      { type: 'user', text: 'Second message.' },
      { type: 'user', text: 'Third message.' },
    ],
  )
  const ownMessages = Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  mockConversationMessageBounds(
    requireElement(
      container.querySelector<HTMLElement>('.conversation-scroll'),
    ),
    ownMessages,
    [
      { top: 120, height: 30 },
      { top: 200, height: 30 },
      { top: 500, height: 30 },
    ],
  )

  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })

  expect(scrollIntoView.mock.contexts).toEqual([ownMessages[1], ownMessages[2]])
})

it('opens one message toolbar from the keyboard-focused conversation with arrow keys', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    { type: 'user', text: 'First message.' },
    {
      type: 'assistant',
      id: 'fixture-second-message',
      text: 'Second message.',
    },
    {
      type: 'assistant',
      text: 'Third message.',
    },
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Fourth message.' }],
    },
  ])

  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const messages = Array.from(
    container.querySelectorAll<HTMLElement>(
      '.chat-user-group, .chat-assistant-message',
    ),
  ).filter(
    (message) =>
      message.querySelector('.message-actions-toolbar button') !== null,
  )
  vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(
    () => undefined,
  )
  mockConversationMessageBounds(scrollContainer, messages, [
    { top: 150, height: 30 },
    { top: 150, height: 30 },
    { top: 250, height: 30 },
    { top: 500, height: 30 },
  ])

  const sentinel = document.createElement('button')
  document.body.insertBefore(sentinel, container)
  for (const element of container.querySelectorAll<HTMLElement>(
    'button, a, input, select, textarea, [tabindex]',
  )) {
    if (element !== scrollContainer) element.tabIndex = -1
  }
  try {
    sentinel.focus()
    await act(async () => userEvent.tab())
    const listReceivedKeyboardFocus =
      document.activeElement === scrollContainer &&
      scrollContainer.matches(':focus-visible')
    const firstEvent = dispatchKeyInAct(scrollContainer, 'ArrowDown')
    const selectedAfterFirst = messages.findIndex((message) =>
      message.contains(document.activeElement),
    )
    const tabIndexesAfterFirst = messages.map((message) =>
      Array.from(
        message.querySelectorAll<HTMLButtonElement>(
          '.message-actions-toolbar button',
        ),
      ).map((button) => String(button.tabIndex)),
    )
    const nextEvent = dispatchKeyInAct(
      requireElement(document.activeElement),
      'ArrowDown',
    )
    const selectedAfterNext = messages.findIndex((message) =>
      message.contains(document.activeElement),
    )
    const tabIndexesAfterNext = messages.map((message) =>
      Array.from(
        message.querySelectorAll<HTMLButtonElement>(
          '.message-actions-toolbar button',
        ),
      ).map((button) => String(button.tabIndex)),
    )
    const secondNextEvent = dispatchKeyInAct(
      requireElement(document.activeElement),
      'ArrowDown',
    )

    const snapshot = () => ({
      conversationTabIndex: scrollContainer.tabIndex,
      listReceivedKeyboardFocus,
      selectedAfterFirst,
      tabIndexesAfterFirst,
      selectedAfterNext,
      tabIndexesAfterNext,
      selectedAfterSecondNext: messages.findIndex((message) =>
        message.contains(document.activeElement),
      ),
      tabIndexesAfterSecondNext: messages.map((message) =>
        Array.from(
          message.querySelectorAll<HTMLButtonElement>(
            '.message-actions-toolbar button',
          ),
        ).map((button) => String(button.tabIndex)),
      ),
      messageTabIndexes: messages.map(
        (message) =>
          message.querySelector('.message-actions')?.getAttribute('tabindex') ??
          'none',
      ),
      defaultPrevented: [
        firstEvent.defaultPrevented,
        nextEvent.defaultPrevented,
        secondNextEvent.defaultPrevented,
      ],
    })
    expect(snapshot()).toEqual({
      conversationTabIndex: 0,
      listReceivedKeyboardFocus: true,
      selectedAfterFirst: 0,
      tabIndexesAfterFirst: [['0'], ['-1', '-1'], ['-1'], ['-1']],
      selectedAfterNext: 1,
      tabIndexesAfterNext: [['-1'], ['0', '0'], ['-1'], ['-1']],
      selectedAfterSecondNext: 2,
      tabIndexesAfterSecondNext: [['-1'], ['-1', '-1'], ['0'], ['-1']],
      messageTabIndexes: ['none', 'none', 'none', 'none'],
      defaultPrevented: [true, true, true],
    })
  } finally {
    sentinel.remove()
  }
})

it('leaves arrow keys to scroll after pointer focus on the conversation', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    { type: 'user', text: 'A message.' },
    {
      type: 'assistant',
      id: 'fixture-message-id',
      text: 'Another message.',
    },
  ])

  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const message = requireElement(
    container.querySelector<HTMLElement>('.chat-user-group'),
  )
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  await userEvent.click(scrollContainer)
  const listReceivedPointerFocus = document.activeElement === scrollContainer
  const listFocusVisible = scrollContainer.matches(':focus-visible')

  const downEvent = dispatchKeyInAct(scrollContainer, 'ArrowDown')

  const actual = [
    String(listReceivedPointerFocus),
    String(listFocusVisible),
    String(downEvent.defaultPrevented),
    String(message.contains(document.activeElement)),
    String(scrollIntoView.mock.calls.length),
  ].join('\n')
  expect(actual).toEqual('true\nfalse\nfalse\nfalse\n0')
})

it('removes the navigation highlight after one and a half seconds', async () => {
  vi.useFakeTimers()
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    { type: 'user', text: 'An earlier message.' },
    { type: 'user', text: 'A later message.' },
  ])

  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const ownMessages = Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
  const laterMessage = requireElement(ownMessages[1] ?? null)
  vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(
    () => undefined,
  )
  mockConversationMessageBounds(scrollContainer, ownMessages, [
    { top: 40, height: 30 },
    { top: 500, height: 30 },
  ])

  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  const highlightedBeforeTimeout =
    laterMessage.getAttribute('data-own-message-highlighted') === 'true'
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_500)
  })

  const snapshot = () => ({
    highlightedBeforeTimeout,
    highlightedAfterTimeout:
      laterMessage.getAttribute('data-own-message-highlighted') === 'true',
  })
  expect(snapshot()).toEqual({
    highlightedBeforeTimeout: true,
    highlightedAfterTimeout: false,
  })
})

it.each([{ source: 'poll' }, { source: 'older load' }])(
  'does not jump when the linked message arrives from a later $source',
  ({ source }) => {
    const onConsumed = vi.fn()
    const scrollIntoView = vi
      .spyOn(HTMLElement.prototype, 'scrollIntoView')
      .mockImplementation(() => undefined)
    const currentMessage: ChatItem = {
      type: 'assistant',
      id: 'fixture-current-message',
      text: 'The current message.',
    }
    const linkedMessage: ChatItem = {
      type: 'assistant',
      id: 'fixture-linked-message',
      text: 'A linked message loaded later.',
    }
    renderLinkedMessageHighlight([currentMessage], onConsumed)
    const messagesAfterArrival =
      source === 'poll'
        ? [currentMessage, linkedMessage]
        : [linkedMessage, currentMessage]
    renderLinkedMessageHighlight(messagesAfterArrival, onConsumed)

    const target = requireElement(
      container.querySelector<HTMLElement>(
        '[data-message-id="fixture-linked-message"]',
      ),
    )
    const snapshot = () => ({
      highlighted:
        target.getAttribute('data-conversation-message-highlighted') ?? null,
      scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
      consumedCalls: onConsumed.mock.calls,
    })

    expect(snapshot()).toEqual({
      highlighted: null,
      scrollOptions: [],
      consumedCalls: [[]],
    })
  },
)

it('scrolls to the linked card and highlights it', () => {
  const onConsumed = vi.fn<() => void>()
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  const todo = (seq: number): ChatItem => ({
    type: 'todo',
    seq,
    title: 'Check the sample page',
    detail: null,
    completed: true,
    resolution: 'completed',
    comment: null,
  })
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <LinkedMessageHighlightHarness
        messages={[todo(1), todo(2)]}
        onConsumed={onConsumed}
        linkedMessageId="todo-2"
      />,
    )
  })

  const getActual = () => ({
    highlighted: Array.from(
      container.querySelectorAll('[data-conversation-message-highlighted]'),
      (element) => element.getAttribute('data-conversation-card-id'),
    ),
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
    consumedCalls: onConsumed.mock.calls,
  })
  expect(getActual()).toEqual({
    highlighted: [JSON.stringify(['fixture-session', 'todo', 2])],
    scrollOptions: [{ block: 'center', behavior: 'instant' }],
    consumedCalls: [[]],
  })
})

it('keeps the linked message pending after a transient lookup failure', () => {
  const onConsumed = vi.fn<() => void>()
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  const currentMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-current-message',
    text: 'The current message.',
  }
  const linkedMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-linked-message',
    text: 'A linked message loaded after retry.',
  }
  renderLinkedMessageHighlight([currentMessage], onConsumed, false, true)
  const failedLookupSnapshot = () => ({
    highlighted:
      container
        .querySelector('[data-message-id="fixture-current-message"]')
        ?.getAttribute('data-conversation-message-highlighted') ?? null,
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
    consumedCalls: onConsumed.mock.calls.map((call) => [...call]),
  })
  const failedLookup = failedLookupSnapshot()

  renderLinkedMessageHighlight([currentMessage, linkedMessage], onConsumed)
  const target = requireElement(
    container.querySelector<HTMLElement>(
      '[data-message-id="fixture-linked-message"]',
    ),
  )
  const recoveredLookup = () => ({
    highlighted:
      target.getAttribute('data-conversation-message-highlighted') ?? null,
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
    consumedCalls: onConsumed.mock.calls.map((call) => [...call]),
  })

  const snapshot = () => ({
    failedLookup,
    recoveredLookup: recoveredLookup(),
  })

  expect(snapshot()).toEqual({
    failedLookup: {
      highlighted: null,
      scrollOptions: [],
      consumedCalls: [],
    },
    recoveredLookup: {
      highlighted: 'true',
      scrollOptions: [{ block: 'center', behavior: 'instant' }],
      consumedCalls: [[]],
    },
  })
})

it('keeps an unloaded linked message while its lookup is pending', () => {
  const onConsumed = vi.fn<() => void>()
  const currentMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-current-message',
    text: 'The current message.',
  }
  renderLinkedMessageHighlight([currentMessage], onConsumed, false, false, true)

  const snapshot = () => ({
    highlighted:
      container
        .querySelector('[data-message-id="fixture-current-message"]')
        ?.getAttribute('data-conversation-message-highlighted') ?? null,
    consumedCalls: onConsumed.mock.calls.map((call) => [...call]),
  })

  expect(snapshot()).toEqual({
    highlighted: null,
    consumedCalls: [],
  })
})

it('keeps the linked message highlight through StrictMode effect replay', () => {
  const onConsumed = vi.fn()
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  const message: ChatItem = {
    type: 'assistant',
    id: 'fixture-linked-message',
    text: 'A linked message.',
  }
  renderLinkedMessageHighlight([message], onConsumed, true)
  const target = requireElement(
    container.querySelector<HTMLElement>(
      '[data-message-id="fixture-linked-message"]',
    ),
  )

  const snapshot = () => ({
    highlighted:
      target.getAttribute('data-conversation-message-highlighted') ?? null,
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
    consumedCalls: onConsumed.mock.calls,
  })
  expect(snapshot()).toEqual({
    highlighted: 'true',
    scrollOptions: [{ block: 'center', behavior: 'instant' }],
    consumedCalls: [[]],
  })
})

it('removes the linked message highlight after one and a half seconds', async () => {
  vi.useFakeTimers()
  const onConsumed = vi.fn()
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  const message: ChatItem = {
    type: 'assistant',
    id: 'fixture-linked-message',
    text: 'A linked message.',
  }
  renderLinkedMessageHighlight([message], onConsumed)
  const target = requireElement(
    container.querySelector<HTMLElement>(
      '[data-message-id="fixture-linked-message"]',
    ),
  )
  const highlightedBeforeTimeout =
    target.getAttribute('data-conversation-message-highlighted') === 'true'
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_500)
  })

  const snapshot = () => ({
    highlightedBeforeTimeout,
    highlightedAfterTimeout:
      target.getAttribute('data-conversation-message-highlighted') === 'true',
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
    consumedCalls: onConsumed.mock.calls,
  })
  expect(snapshot()).toEqual({
    highlightedBeforeTimeout: true,
    highlightedAfterTimeout: false,
    scrollOptions: [{ block: 'center', behavior: 'instant' }],
    consumedCalls: [[]],
  })
})

it('keeps the latest navigation highlight when an earlier timer expires', async () => {
  vi.useFakeTimers()
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    { type: 'user', text: 'An earlier message.' },
    { type: 'user', text: 'A middle message.' },
    { type: 'user', text: 'A later message.' },
  ])

  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const ownMessages = Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
  vi.spyOn(HTMLElement.prototype, 'scrollIntoView').mockImplementation(
    () => undefined,
  )
  const messageBounds = ownMessages.map((message) =>
    vi.spyOn(message, 'getBoundingClientRect'),
  )
  vi.spyOn(scrollContainer, 'getBoundingClientRect').mockReturnValue(
    DOMRect.fromRect({ x: 0, y: 100, width: 400, height: 300 }),
  )
  vi.spyOn(scrollContainer, 'clientHeight', 'get').mockReturnValue(300)
  const setMessageBounds = (tops: readonly number[]) => {
    messageBounds.forEach((bounds, index) => {
      bounds.mockReturnValue(
        DOMRect.fromRect({
          x: 0,
          y: tops[index] ?? 0,
          width: 300,
          height: 30,
        }),
      )
    })
  }

  setMessageBounds([40, 200, 500])
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })
  dispatchKeyInAct(window, 'ArrowDown', { altKey: true })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(500)
  })
  const highlightedAfterEarlierDeadline = ownMessages.map(
    (message) =>
      message.getAttribute('data-own-message-highlighted') === 'true',
  )

  setMessageBounds([40, 500, 200])
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })

  const snapshot = () => ({
    highlightedAfterEarlierDeadline,
    highlightedAfterNextNavigation: ownMessages.map(
      (message) =>
        message.getAttribute('data-own-message-highlighted') === 'true',
    ),
  })
  expect(snapshot()).toEqual({
    highlightedAfterEarlierDeadline: [false, false, true],
    highlightedAfterNextNavigation: [false, true, false],
  })
})

it('starts with the first own message when the viewport is above the conversation', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    { type: 'user', text: 'An earlier message.' },
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'A queued message.' }],
    },
  ])

  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const ownMessages = Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
  const firstMessage = requireElement(ownMessages[0] ?? null)
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  mockConversationMessageBounds(scrollContainer, ownMessages, [
    { top: 500, height: 30 },
    { top: 600, height: 30 },
  ])

  const previousEvent = dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  const nextEvent = dispatchKeyInAct(window, 'ArrowDown', { altKey: true })

  const actual = () => ({
    scrollTargets: scrollIntoView.mock.contexts,
    defaultPrevented: [
      previousEvent.defaultPrevented,
      nextEvent.defaultPrevented,
    ],
  })
  expect(actual()).toEqual({
    scrollTargets: [firstMessage],
    defaultPrevented: [true, true],
  })
})

it('leaves populated text fields alone and allows empty or unfocused shortcuts', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [
    { type: 'user', text: 'An earlier message.' },
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'A queued message.' }],
    },
    {
      type: 'user',
      text: 'A later message.',
    },
  ])

  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const ownMessages = Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
  const earlierMessage = requireElement(ownMessages[0] ?? null)
  const laterMessage = requireElement(ownMessages[2] ?? null)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const input = document.createElement('input')
  requireElement(container.querySelector('.conversation-pane')).append(input)
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  mockConversationMessageBounds(scrollContainer, ownMessages, [
    { top: 40, height: 30 },
    { top: 120, height: 30 },
    { top: 500, height: 30 },
  ])

  setTextareaValue(textarea, 'Keep editing this draft')
  input.value = 'Keep editing this field'
  const populatedInputEvent = dispatchKeyInAct(input, 'ArrowDown', {
    altKey: true,
  })
  const populatedEvent = dispatchKeyInAct(textarea, 'ArrowUp', {
    altKey: true,
  })
  setTextareaValue(textarea, '')
  textarea.focus()
  const emptyEvent = dispatchKeyInAct(textarea, 'ArrowUp', { altKey: true })
  const unfocusedEvent = dispatchKeyInAct(window, 'ArrowDown', {
    altKey: true,
  })

  const actual = () => ({
    scrollTargets: scrollIntoView.mock.contexts,
    focusRemainsInComposer: document.activeElement === textarea,
    defaultPrevented: [
      populatedInputEvent.defaultPrevented,
      populatedEvent.defaultPrevented,
      emptyEvent.defaultPrevented,
      unfocusedEvent.defaultPrevented,
    ],
  })
  expect(actual()).toEqual({
    scrollTargets: [earlierMessage, laterMessage],
    focusRemainsInComposer: true,
    defaultPrevented: [false, false, true, true],
  })
})

it('ignores Alt-arrow shortcuts on mobile', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(
    onAction,
    session,
    undefined,
    [{ type: 'user', text: 'A message.' }],
    actions,
    true,
  )
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )

  const previousEvent = dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  const nextEvent = dispatchKeyInAct(window, 'ArrowDown', { altKey: true })

  const actual = () => ({
    scrollTargets: scrollIntoView.mock.contexts,
    conversationTabIndex: scrollContainer.getAttribute('tabindex'),
    defaultPrevented: [
      previousEvent.defaultPrevented,
      nextEvent.defaultPrevented,
    ],
  })
  expect(actual()).toEqual({
    scrollTargets: [],
    conversationTabIndex: null,
    defaultPrevented: [false, false],
  })
})

it('shows desktop newline shortcuts with the applicable interrupt hint', () => {
  const onAction = () => Promise.resolve(true)
  renderView(onAction)
  const interruptibleHint =
    container.querySelector('.composer-key-hint')?.textContent
  const ownMessageHint = container.querySelector(
    '.composer-key-hint2',
  )?.textContent
  renderView(onAction, session, undefined, [], { ...actions, interrupt: false })
  const nonInterruptibleHint =
    container.querySelector('.composer-key-hint')?.textContent

  const snapshot = () => ({
    interruptibleHint,
    nonInterruptibleHint,
    ownMessageHint,
  })
  expect(snapshot()).toEqual({
    interruptibleHint: '↵ Send · ⇧↵ / ⌥↵ New line · Esc Interrupt',
    nonInterruptibleHint: '↵ Send · ⇧↵ / ⌥↵ New line',
    ownMessageHint: '⌥↑ / ⌥↓ My messages',
  })
})

it('keeps Enter for newlines and exposes mobile conversation actions', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [question], actions, true)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )

  const enterEvent = dispatchKeyInAct(textarea, 'Enter')
  const shiftEnterEvent = dispatchKeyInAct(textarea, 'Enter', {
    shiftKey: true,
  })
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>('.mobile-interrupt-button'),
    ).click()
  })

  const snapshot = () => ({
    actions: onAction.mock.calls,
    defaultPrevented: [
      enterEvent.defaultPrevented,
      shiftEnterEvent.defaultPrevented,
    ],
    keyboardHint: container.querySelector('.composer-key-hint')?.textContent,
    keyboardHint2:
      container.querySelector('.composer-key-hint2')?.textContent ?? null,
    choiceShortcutBadges: container.querySelectorAll(
      '.chat-question-choices kbd',
    ).length,
    interruptLabel: container
      .querySelector('.mobile-interrupt-button')
      ?.getAttribute('aria-label'),
    interruptBusy: container
      .querySelector('.mobile-interrupt-button')
      ?.getAttribute('aria-busy'),
  })
  const duringInterrupt = snapshot()
  await act(async () => {
    await Promise.resolve()
  })
  expect(duringInterrupt).toEqual({
    actions: [['interrupt']],
    defaultPrevented: [false, false],
    keyboardHint: '',
    keyboardHint2: null,
    choiceShortcutBadges: 0,
    interruptLabel: 'Interrupting…',
    interruptBusy: 'true',
  })
})

it('does not send while Enter confirms an IME composition', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'A composed message')
  const composingEvent = new KeyboardEvent('keydown', {
    key: 'Enter',
    bubbles: true,
    cancelable: true,
    isComposing: true,
  })
  const legacyImeEvent = new KeyboardEvent('keydown', {
    key: 'Enter',
    bubbles: true,
    cancelable: true,
  })
  Object.defineProperty(legacyImeEvent, 'keyCode', { value: 229 })
  act(() => {
    textarea.dispatchEvent(composingEvent)
    textarea.dispatchEvent(legacyImeEvent)
  })

  const snapshot = () => ({
    actions: onAction.mock.calls,
    defaultPrevented: [
      composingEvent.defaultPrevented,
      legacyImeEvent.defaultPrevented,
    ],
    draft: textarea.value,
  })
  expect(snapshot()).toEqual({
    actions: [],
    defaultPrevented: [false, false],
    draft: 'A composed message',
  })
})

it('interrupts the session on Escape', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction)
  const textarea = requireElement(container.querySelector('textarea'))
  const event = dispatchKeyInAct(textarea, 'Escape')

  const actual = JSON.stringify([onAction.mock.calls, event.defaultPrevented])
  const expected = JSON.stringify([[['interrupt']], true])
  expect(actual).toBe(expected)
})

it('sends one interrupt while its request is pending', async () => {
  let finishInterrupt: (succeeded: boolean) => void = () => undefined
  const pendingInterrupt = new Promise<boolean>((resolve) => {
    finishInterrupt = resolve
  })
  const onAction = vi.fn(() => pendingInterrupt)
  renderView(onAction, session, undefined, [], actions, true)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  dispatchKeyInAct(textarea, 'Escape')
  dispatchKeyInAct(textarea, 'Escape')
  const button = requireElement(
    container.querySelector<HTMLButtonElement>('.mobile-interrupt-button'),
  )
  act(() => {
    button.click()
  })
  const during = {
    actions: onAction.mock.calls,
    interruptDisabled: button.disabled,
  }

  await act(async () => {
    finishInterrupt(true)
    await pendingInterrupt
  })

  const snapshot = () => ({
    during,
    after: {
      actions: onAction.mock.calls,
      interruptDisabled: button.disabled,
    },
  })
  const expected = {
    during: { actions: [['interrupt']], interruptDisabled: true },
    after: { actions: [['interrupt']], interruptDisabled: false },
  }
  expect(snapshot()).toEqual(expected)
})

it('does not use question shortcuts while typing', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction)
  const textarea = requireElement(container.querySelector('textarea'))
  const event = dispatchKeyInAct(textarea, '1')

  const actual = JSON.stringify([onAction.mock.calls, event.defaultPrevented])
  const expected = JSON.stringify([[], false])
  expect(actual).toBe(expected)
})

it('selects the parent session from the desktop header link', () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  renderView(
    vi.fn(() => Promise.resolve(true)),
    { ...session, parent: { id: 'parent-session', title: 'Parent session' } },
    onSelectSession,
  )

  const parentLink = requireElement(
    container.querySelector<HTMLAnchorElement>('.conversation-parent'),
  )
  act(() => {
    parentLink.click()
  })

  const snapshot = () => ({
    selectedSessions: onSelectSession.mock.calls,
    title: parentLink.getAttribute('title'),
    ariaLabel: parentLink.getAttribute('aria-label'),
  })
  expect(snapshot()).toEqual({
    selectedSessions: [['parent-session']],
    title: 'Parent session',
    ariaLabel: 'Parent session: Parent session',
  })
})

function SessionUsagePublisher({ usage }: { usage: AgentUsage }) {
  const { onUsage } = useAgentUsageContext()
  useEffect(() => {
    onUsage(usage)
  }, [onUsage, usage])
  return null
}

it('shows the left-out header items in the phone sheet and opens the parent from it', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  const usage: AgentUsage = {
    sessions: [
      {
        sessionId: session.id,
        engine: 'claude',
        model: 'Sample 1.0',
        effort: 'medium',
        context: {
          usedTokens: 84_300,
          windowTokens: 200_000,
          usedPercentage: 42,
        },
        rateLimits: { fiveHour: null, sevenDay: null },
        version: '2.4.0',
        observedAt: '2026-12-01T10:42:00.000Z',
      },
    ],
    quotas: { claude: null, codex: null },
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => Promise.resolve(jsonResponse({}))),
  )
  function ParentHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <AgentUsageProvider>
        <SessionUsagePublisher usage={usage} />
        <ConversationPane
          session={{
            ...session,
            branch: 'feature/queue-recovery',
            parent: { id: 'parent-session', title: 'Parent session' },
          }}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={onSelectSession}
          isMobile
          sessionInfoOpen={sessionInfoOpen}
          onToggleSessionInfo={() => {
            setSessionInfoOpen((open) => !open)
          }}
          onCloseSessionInfo={() => {
            setSessionInfoOpen(false)
          }}
        />
      </AgentUsageProvider>
    )
  }
  root = createRoot(container)
  await act(async () => {
    root?.render(<ParentHarness />)
    await Promise.resolve()
  })
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.session-heading-info-button',
      ),
    ).click()
  })
  const summary = Array.from(
    requireElement(container.querySelector('.session-info-sheet-summary'))
      .children,
    (row) =>
      row.querySelector('.session-repo-label') === null
        ? row.textContent
        : [
            row.querySelector('.session-repo-label')?.textContent,
            row.querySelector('.session-branch')?.textContent,
          ],
  )
  act(() => {
    requireElement(
      container.querySelector<HTMLAnchorElement>('.session-info-sheet-parent'),
    ).click()
  })

  const snapshot = () => ({
    summary,
    selectedSessions: onSelectSession.mock.calls,
    sheetOpen: container.querySelector('.session-info-sheet') !== null,
  })
  expect(snapshot()).toEqual({
    summary: [
      'ParentParent session▸',
      [session.repo, 'feature/queue-recovery'],
      'claude Sample 1.0 (medium)',
      '84.3k (42%) · v2.4.0',
    ],
    selectedSessions: [['parent-session']],
    sheetOpen: false,
  })
})

it.each([
  { description: 'a long title', editing: false },
  { description: 'the title editor', editing: true },
])(
  'keeps the phone header 48px tall with $description',
  async ({ editing }) => {
    renderView(
      vi.fn().mockResolvedValue(true),
      {
        ...session,
        title:
          'Review recurring delivery failures across multiple retry stages and keep requests ordered',
      },
      undefined,
      [],
      actions,
      true,
    )
    if (editing) {
      await openMobileActionsMenu()
      await act(async () => {
        mobileActionMenuItem('Edit title').click()
        await new Promise((resolve) => window.setTimeout(resolve, 0))
      })
    }

    const header = requireElement(
      container.querySelector<HTMLElement>('.conversation-header'),
    )
    const bounds = header.getBoundingClientRect()
    const controls = Array.from(
      header.querySelectorAll<HTMLElement>('button, input'),
    )
    const snapshot = () => ({
      height: bounds.height,
      editing: header.querySelector('input') !== null,
      controlsOutside: controls.filter((control) => {
        const box = control.getBoundingClientRect()
        return (
          box.top < bounds.top ||
          box.bottom > bounds.bottom ||
          box.left < bounds.left ||
          box.right > bounds.right
        )
      }).length,
    })
    expect(snapshot()).toEqual({ height: 48, editing, controlsOutside: 0 })
  },
)

it.each([
  { layout: 'desktop', isMobile: false },
  { layout: 'iPhone', isMobile: true },
])(
  'does not render a parent link without a parent on $layout',
  ({ isMobile }) => {
    renderView(
      vi.fn().mockResolvedValue(true),
      session,
      undefined,
      [],
      actions,
      isMobile,
    )

    const snapshot = () =>
      container.querySelector(
        '.conversation-parent, .mobile-conversation-parent',
      )

    expect(snapshot()).toBeNull()
  },
)

it('uses the session heading fallback for an untitled parent', () => {
  renderView(vi.fn().mockResolvedValue(true), {
    ...session,
    parent: { id: 'parent-session', title: null },
  })

  const parentLink = requireElement(
    container.querySelector<HTMLAnchorElement>('.conversation-parent'),
  )
  const snapshot = () => ({
    text: parentLink.querySelector('span:first-child')?.textContent ?? null,
    title: parentLink.getAttribute('title'),
    ariaLabel: parentLink.getAttribute('aria-label'),
  })
  expect(snapshot()).toEqual({
    text: UNTITLED_SESSION_TITLE,
    title: UNTITLED_SESSION_TITLE,
    ariaLabel: `Parent session: ${UNTITLED_SESSION_TITLE}`,
  })
})

it('links known session IDs in user, rich user, and assistant messages', () => {
  const linkedSession: Session = {
    ...session,
    id: '11111111-1111-4111-8111-111111111111',
    category: 'done',
    title: 'Inspect the retry path',
    project: 'example toolkit',
  }
  const onSelectSession = vi.fn<(id: string) => void>()
  renderView(
    vi.fn().mockResolvedValue(true),
    session,
    onSelectSession,
    [
      { type: 'user', text: `Use ${linkedSession.id}` },
      {
        type: 'user_with_content',
        content: [{ type: 'text', text: `Inspect ${linkedSession.id}` }],
      },
      { type: 'assistant', text: `I found ${linkedSession.id}` },
    ],
    actions,
    false,
    [],
    [linkedSession],
  )

  const links = Array.from(
    container.querySelectorAll<HTMLAnchorElement>(
      '.chat-user-message a, .chat-assistant-message a',
    ),
  )
  for (const link of links) {
    act(() => {
      link.click()
    })
  }

  const expected = {
    messageClasses: [
      'chat-user-group',
      'chat-user-group',
      'chat-assistant-message',
    ],
    linkHrefs: [
      `?session=${linkedSession.id}&screen=conversation`,
      `?session=${linkedSession.id}&screen=conversation`,
      `?session=${linkedSession.id}&screen=conversation`,
    ],
    selectedIds: [linkedSession.id, linkedSession.id, linkedSession.id],
  }
  const getActual = () => ({
    messageClasses: links.map((link) => link.closest('article')?.className),
    linkHrefs: links.map((link) => link.getAttribute('href')),
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual(expected)
})

it('marks a queued prompt below the delivered conversation', () => {
  renderView(vi.fn().mockResolvedValue(true), session, undefined, [
    { type: 'user', text: 'Please summarize the current changes.' },
    { type: 'assistant', text: 'I am reviewing the current changes.' },
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Also check the error handling.' }],
    },
  ])

  const actual = Array.from(
    container.querySelectorAll<HTMLElement>(
      '.chat-user-group, .chat-assistant-message',
    ),
  ).map((message) => ({
    className: message.className,
    label: message.querySelector('.chat-from')?.textContent ?? null,
    text: message.querySelector('.markdown-message')?.textContent ?? null,
    bubbleClassName:
      message.querySelector('.chat-user-message')?.className ?? null,
  }))

  expect(actual).toEqual([
    {
      className: 'chat-user-group',
      label: 'You',
      text: 'Please summarize the current changes.',
      bubbleClassName: 'markdown-message chat-user-message',
    },
    {
      className: 'chat-assistant-message',
      label: null,
      text: 'I am reviewing the current changes.',
      bubbleClassName: null,
    },
    {
      className: 'chat-user-group',
      label: 'You · Queued',
      text: 'Also check the error handling.',
      bubbleClassName: 'markdown-message chat-user-message',
    },
  ])
})

it('shows a local time on system event rows', () => {
  const timestamp = '2026-06-01T12:00:00Z'
  const localTime = formatMessageTime(timestamp) ?? 'invalid timestamp'
  renderView(() => Promise.resolve(true), session, undefined, [
    {
      type: 'event',
      kind: 'system',
      text: 'A synthetic operation was blocked.',
      failed: true,
      timestamp,
    },
  ])

  const event = container.querySelector<HTMLElement>('.chat-event')
  const getActual = () => ({
    text: event?.querySelector('.chat-event-text')?.textContent ?? null,
    time: event?.querySelector('time')?.textContent ?? null,
    dateTime: event?.querySelector('time')?.getAttribute('dateTime') ?? null,
    kind: event?.getAttribute('data-kind') ?? null,
    failed: event?.getAttribute('data-failed') ?? null,
  })
  expect(getActual()).toEqual({
    text: 'A synthetic operation was blocked.',
    time: localTime,
    dateTime: timestamp,
    kind: 'system',
    failed: 'true',
  })
})

it('renders vibe mode changes as centered events with a time separator', () => {
  const offTimestamp = '2026-06-01T12:10:00Z'
  const onTimestamp = '2026-06-01T12:20:00Z'
  const events = [
    {
      type: 'event' as const,
      kind: 'armyknife' as const,
      text: 'Vibe mode turned off',
      failed: false,
      timestamp: offTimestamp,
    },
    {
      type: 'event' as const,
      kind: 'armyknife' as const,
      text: 'Vibe mode turned on',
      failed: false,
      timestamp: onTimestamp,
    },
  ]
  renderView(() => Promise.resolve(true), session, undefined, events)

  const actual = Array.from(
    container.querySelectorAll<HTMLElement>('.chat-event'),
  ).map((event) => ({
    text: event.querySelector('.chat-event-text')?.textContent ?? null,
    separator:
      event.querySelector('.chat-event-separator')?.textContent ?? null,
    time: event.querySelector('time')?.textContent ?? null,
    kind: event.getAttribute('data-kind'),
    alignSelf: getComputedStyle(event).alignSelf,
  }))
  expect(actual).toEqual([
    {
      text: 'Vibe mode turned off',
      separator: '·',
      time: formatMessageTime(offTimestamp),
      kind: 'armyknife',
      alignSelf: 'center',
    },
    {
      text: 'Vibe mode turned on',
      separator: '·',
      time: formatMessageTime(onTimestamp),
      kind: 'armyknife',
      alignSelf: 'center',
    },
  ])
})

it('renders compact boundaries as a distinct conversation event', () => {
  renderView(() => Promise.resolve(true), session, undefined, [
    {
      type: 'event',
      kind: 'compact_boundary',
      text: 'Context compacted',
      failed: false,
    },
  ])

  const event = container.querySelector<HTMLElement>('.chat-event')
  const getActual = () => ({
    text: event?.querySelector('.chat-event-text')?.textContent ?? null,
    kind: event?.getAttribute('data-kind') ?? null,
  })
  expect(getActual()).toEqual({
    text: 'Context compacted',
    kind: 'compact_boundary',
  })
})

it('shows peer images and files once a message is opened', () => {
  const linkedSession: Session = {
    ...session,
    id: 'fictional-peer-session',
    category: 'in_progress',
    title: 'Build verification',
  }
  const onSelectSession = vi.fn<(id: string) => void>()
  renderView(
    vi.fn().mockResolvedValue(true),
    session,
    onSelectSession,
    [
      {
        type: 'peer',
        direction: 'to',
        session_id: linkedSession.id,
        content: [
          { type: 'text', text: 'Please check the fictional output.' },
          {
            type: 'image',
            source: '/api/images/fixture-peer-image.png',
            available: false,
          },
        ],
      },
      {
        type: 'peer',
        direction: 'from',
        session_id: linkedSession.id,
        content: [
          { type: 'text', text: 'The fictional output passed.' },
          {
            type: 'image',
            source: '/api/images/fixture-peer-image.png',
            available: true,
          },
          { type: 'file', name: 'fixture-peer-layout.html' },
        ],
      },
    ],
    actions,
    false,
    [],
    [linkedSession],
  )

  const peerLink = requireElement(
    container.querySelector<HTMLAnchorElement>(
      '.chat-peer-message-from .reference-link',
    ),
  )
  for (const toggle of container.querySelectorAll<HTMLButtonElement>(
    '.chat-peer-toggle',
  )) {
    act(() => {
      toggle.click()
    })
  }
  act(() => {
    peerLink.click()
  })

  const snapshot = () => ({
    sessionLinkHref: peerLink.getAttribute('href'),
    items: Array.from(
      container.querySelectorAll<HTMLElement>('.chat-peer-message'),
      (element) => ({
        className: element.className,
        text: element.textContent,
        imageSources: Array.from(
          element.querySelectorAll<HTMLImageElement>('img'),
          (image) => image.getAttribute('src'),
        ),
        unavailableImageText: element.querySelector(
          '.chat-peer-image-unavailable',
        )?.textContent,
        fileNames: Array.from(
          element.querySelectorAll<HTMLElement>('.chat-peer-file'),
          (file) => file.textContent,
        ),
      }),
    ),
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  })
  const expected = {
    sessionLinkHref: `?session=${linkedSession.id}&screen=conversation`,
    items: [
      {
        className: 'chat-peer-message chat-peer-message-to',
        text: 'ToBuild verificationPlease check the fictional output.▾Please check the fictional output.Image no longer available',
        imageSources: [],
        unavailableImageText: 'Image no longer available',
        fileNames: [],
      },
      {
        className: 'chat-peer-message chat-peer-message-from',
        text: 'FromBuild verificationThe fictional output passed.▾The fictional output passed.fixture-peer-layout.html',
        imageSources: ['/api/images/fixture-peer-image.png'],
        unavailableImageText: undefined,
        fileNames: ['fixture-peer-layout.html'],
      },
    ],
    selectedIds: [linkedSession.id],
  }
  expect(snapshot()).toEqual(expected)
})

it('shows the primary task of a session in its peer heading card', async () => {
  const linkedSession: Session = {
    ...session,
    id: 'fictional-peer-session',
    category: 'in_progress',
    kind: 'Review',
    title: 'Review task links',
    preview: 'Check the linked task summary.',
    elapsedSeconds: 120,
    engine: 'claude',
    workType: 'PM',
    task: {
      id: 'fixture-task-one',
      number: 71,
      title: 'Review the linked task',
      priority: 1,
    },
    tasks: [
      {
        id: 'fixture-task-one',
        number: 71,
        title: 'Review the linked task',
        priority: 1,
      },
      {
        id: 'fixture-task-two',
        number: 72,
        title: 'Confirm the task count',
        priority: 2,
      },
      {
        id: 'fixture-task-three',
        number: 73,
        title: 'Update the overview',
        priority: null,
      },
    ],
    repo: 'sample-org/example-repo',
  }
  const message: ChatItem = {
    type: 'peer',
    direction: 'from',
    session_id: linkedSession.id,
    content: [{ type: 'text', text: 'A fictional peer update.' }],
  }
  renderView(
    vi.fn().mockResolvedValue(true),
    session,
    undefined,
    [message],
    actions,
    false,
    [],
    [linkedSession],
  )

  const peerLink = requireElement(
    container.querySelector<HTMLAnchorElement>(
      '.chat-peer-message-from .reference-link',
    ),
  )
  await act(async () => {
    await userEvent.hover(peerLink)
    await new Promise((resolve) => setTimeout(resolve, 250))
  })

  const openBesideModifier =
    getCommandPaletteShortcut(navigator.platform).modifier === 'metaKey'
      ? '⌘'
      : 'Ctrl'
  const card = requireElement(
    document.querySelector<HTMLElement>('.reference-card'),
  )
  const repository = requireElement(card.querySelector('.reference-card-side'))
  expect(card.textContent.replace(repository.textContent, '[repository]')).toBe(
    `P1 tq-71[repository]Review task linksWorkingCheck the linked task summary. · 2m` +
      `Click to open · ${openBesideModifier}-click to open beside`,
  )
})

it('refreshes peer session labels when the linked session title changes', () => {
  const linkedSession: Session = {
    ...session,
    id: 'fictional-peer-session',
    title: 'Earlier task name',
  }
  const message: ChatItem = {
    type: 'peer',
    direction: 'from',
    session_id: linkedSession.id,
    content: [{ type: 'text', text: 'A fictional update.' }],
  }
  const onAction = vi.fn().mockResolvedValue(true)
  renderView(
    onAction,
    session,
    undefined,
    [message],
    actions,
    false,
    [],
    [linkedSession],
  )
  const labelBeforeRefresh = requireElement(
    container.querySelector<HTMLElement>('.chat-peer-partner'),
  ).textContent

  renderView(
    onAction,
    session,
    undefined,
    [message],
    actions,
    false,
    [],
    [{ ...linkedSession, title: 'Updated task name' }],
  )

  const snapshot = () => ({
    labelBeforeRefresh,
    labelAfterRefresh:
      container.querySelector('.chat-peer-partner')?.textContent,
  })
  expect(snapshot()).toEqual({
    labelBeforeRefresh: 'Earlier task name',
    labelAfterRefresh: 'Updated task name',
  })
})

it('renders file attachments returned by the messages endpoint', async () => {
  const fetcher = vi.fn<typeof fetch>((input) => {
    const response = requestUrl(input).endsWith('/actions')
      ? actions
      : messagesResponse([
          {
            type: 'user_with_content',
            content: [
              { type: 'text', text: 'Inspect this document.' },
              { type: 'file', name: 'sample-layout.html' },
            ],
          },
        ])
    return Promise.resolve(jsonResponse(response))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.chat-user-file')?.textContent ===
        'sample-layout.html',
    ),
  ).toBe(true)

  const snapshot = () => ({
    message: container.querySelector('.chat-user-message')?.textContent,
    attachment: container.querySelector('.chat-user-file')?.textContent,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    message: 'Inspect this document.',
    attachment: 'sample-layout.html',
    alert: null,
  })
})
it('posts a proposal answer to its sequence route and refreshes the conversation', async () => {
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:proposal-action-image')
  const pendingCard: PendingCard = {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: { ...proposal, createdAt: '2026-01-01T00:00:00Z' },
  }
  const answeredProposal: ChatItem = {
    ...proposal,
    answer: { choice: 1, comment: null },
    resolved: true,
  }
  let proposalAnswered = false
  let resolveAnswerPost: ((response: Response) => void) | undefined
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const requests: Array<{
    url: string
    method: string
    body: string | null
  }> = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url =
      typeof input === 'string'
        ? input
        : input instanceof URL
          ? input.toString()
          : input.url
    const method = init?.method ?? 'GET'
    requests.push({
      url,
      method,
      body: typeof init?.body === 'string' ? init.body : null,
    })
    if (method === 'POST') {
      return new Promise<Response>((resolve) => {
        resolveAnswerPost = resolve
      })
    }
    if (url.split('?')[0]?.endsWith('/messages') === true) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(
            [proposalAnswered ? answeredProposal : proposal],
            [],
            {
              start: 0,
              total: 1,
              hasUnansweredProposal: !proposalAnswered,
              ...(proposalAnswered
                ? {}
                : { pendingDescendantCards: [pendingCard] }),
            },
          ),
        ),
      )
    }
    return Promise.resolve(jsonResponse(actions))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 6; index += 1) await Promise.resolve()
  })

  await openPendingCards()
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  const paste = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(paste, 'clipboardData', {
    value: {
      files: [new File(['image'], 'screen.png', { type: 'image/png' })],
    },
  })
  await act(async () => {
    comment.dispatchEvent(paste)
    await new Promise((resolve) => window.setTimeout(resolve, 10))
  })
  const chooseButton = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.chat-proposal-actions .aw-button--primary',
    ),
  )
  await waitForState(
    () => container.querySelector('.attachment-preview-item img') !== null,
  )

  act(() => {
    requireElement(
      container.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      )[1] ?? null,
    ).click()
  })
  await waitForState(() => !chooseButton.disabled)
  act(() => {
    chooseButton.click()
  })
  await waitForState(() =>
    requests.some((request) => request.method === 'POST'),
  )
  expect(
    container.querySelector('.conversation-scroll .chat-proposal-card'),
  ).toBeNull()
  expect(container.querySelector('.pending-cards-line')).toBeNull()
  proposalAnswered = true
  await act(async () => {
    resolveAnswerPost?.(new Response(null, { status: 204 }))
    await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('.conversation-scroll .chat-proposal-card h2')
        ?.textContent === 'Proposal · chose Show the choice earlier',
  )

  const snapshot = () => ({
    post: requests.find((request) => request.method === 'POST') ?? null,
    placeholder: container
      .querySelector<HTMLTextAreaElement>('.conversation-composer textarea')
      ?.getAttribute('placeholder'),
    status: container.querySelector('.chat-proposal-card h2')?.textContent,
  })
  expect(snapshot()).toEqual({
    post: {
      url: '/api/sessions/sample-session/proposals/3/answer',
      method: 'POST',
      body: '{"choice":1,"comment":null,"expectedBody":{"title":"When should the setting take effect?","summary":"Choose how the change is introduced.","options":[{"label":"Use the existing flow","description":"Explain the change before applying it.","pros":["Small change"],"cons":["Adds one step"],"recommended":true},{"label":"Show the choice earlier","description":null,"pros":[],"cons":[],"recommended":false}]},"attachments":[{"name":"screen.png","mimeType":"image/png","size":5,"data":"aW1hZ2U="}]}',
    },
    placeholder: 'Message session',
    status: 'Proposal · chose Show the choice earlier',
  })
})

it('moves the parent pending proposal above the composer without duplicating it', async () => {
  const ownProposal: ChatItem = {
    type: 'proposal',
    seq: 2,
    title: 'Pick a sample route',
    summary: null,
    options: [
      {
        label: 'Use the direct route',
        description: null,
        pros: [],
        cons: [],
        recommended: true,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    comment: null,
  }
  const pendingCard: PendingCard = {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: { ...ownProposal, createdAt: '2026-01-01T00:00:00Z' },
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    return Promise.resolve(
      jsonResponse(
        url.split('?')[0]?.endsWith('/messages') === true
          ? messagesResponse([ownProposal], [], {
              start: 0,
              total: 1,
              hasUnansweredProposal: true,
              pendingDescendantCards: [pendingCard],
            })
          : actions,
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  const lineReady = await waitForState(
    () => container.querySelector('.pending-cards-line') !== null,
  )
  if (!lineReady) throw new Error('Expected the pending cards line')
  async function getRenderedPendingState() {
    const beforeOpen = {
      proposalCardCount: container.querySelectorAll('.chat-proposal-card')
        .length,
      placeholder: container
        .querySelector<HTMLTextAreaElement>(
          'form.conversation-composer:not(.chat-question-composer) textarea',
        )
        ?.getAttribute('placeholder'),
    }
    await openPendingCards()
    return {
      beforeOpen,
      afterOpen: container.querySelectorAll('.chat-proposal-card').length,
    }
  }

  expect(await getRenderedPendingState()).toEqual({
    beforeOpen: { proposalCardCount: 0, placeholder: 'Message session' },
    afterOpen: 1,
  })
})

it('answers a descendant proposal through its owning session and removes it after refresh', async () => {
  const childProposal: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Update retry strategy',
    item: { ...proposal, createdAt: '2026-01-01T00:00:00Z' },
  }
  let proposalAnswered = false
  let selectedSessionId: string | null = null
  container.style.height = '100dvh'
  const requests: Array<{ url: string; method: string }> = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    const method = init?.method ?? 'GET'
    requests.push({ url, method })
    if (method === 'POST') {
      if (url.includes('/proposals/')) proposalAnswered = true
      return Promise.resolve(new Response(null, { status: 204 }))
    }
    return Promise.resolve(
      jsonResponse(
        url.split('?')[0]?.endsWith('/messages') === true
          ? messagesResponse([], [], {
              start: 0,
              total: 0,
              hasUnansweredProposal: !proposalAnswered,
              pendingDescendantCards: proposalAnswered ? [] : [childProposal],
            })
          : actions,
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={(id) => {
          selectedSessionId = id
        }}
      />,
    )
  })
  await openPendingCards()
  const sourceLinkReady = await waitForState(
    () =>
      container.querySelector('.pending-card-item-from')?.textContent ===
      `From ${childProposal.sessionTitle}↗`,
  )
  if (!sourceLinkReady)
    throw new Error('Expected the link to the child session')
  await userEvent.click(
    requireElement(
      container.querySelector<HTMLAnchorElement>('.pending-card-item-from'),
    ),
  )
  const selectFirstOption = requireElement(
    container.querySelector<HTMLInputElement>(
      '.chat-proposal-card .chat-proposal-option input',
    ),
  )
  await userEvent.click(selectFirstOption)
  await userEvent.click(
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-proposal-card .chat-proposal-actions .aw-button--primary',
      ),
    ),
  )
  const childAnswerSent = await waitForState(
    () =>
      requests.some(
        ({ url, method }) =>
          method === 'POST' &&
          url === '/api/sessions/child-session/proposals/3/answer',
      ) && !container.querySelector('.chat-proposal-card'),
  )
  if (!childAnswerSent)
    throw new Error('Expected the child proposal to disappear')

  const snapshot = () => ({
    selectedSessionId,
    answerRequests: requests.filter(({ method }) => method === 'POST'),
    descendantCardVisible:
      container.querySelector('.chat-proposal-card') !== null,
  })
  expect(snapshot()).toEqual({
    selectedSessionId: 'child-session',
    answerRequests: [
      {
        url: '/api/sessions/child-session/proposals/3/answer',
        method: 'POST',
      },
    ],
    descendantCardVisible: false,
  })
})

it('resolves a descendant to-do through its owning session and removes it after refresh', async () => {
  const childTodo: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Update retry strategy',
    item: {
      type: 'todo',
      seq: 5,
      title: 'Check the retry flow',
      detail: 'Confirm one retry reaches the fallback.',
      folded: false,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  }
  let todoCompleted = false
  const requests: Array<{ url: string; method: string }> = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    const method = init?.method ?? 'GET'
    requests.push({ url, method })
    if (method === 'POST') {
      todoCompleted = true
      return Promise.resolve(new Response(null, { status: 204 }))
    }
    return Promise.resolve(
      jsonResponse(
        url.split('?')[0]?.endsWith('/messages') === true
          ? messagesResponse([], [], {
              start: 0,
              total: 0,
              pendingDescendantCards: todoCompleted ? [] : [childTodo],
            })
          : actions,
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await openPendingCards()
  const todoReady = await waitForState(
    () => container.querySelector('.chat-todo-card') !== null,
  )
  if (!todoReady) throw new Error('Expected the child to-do card')
  await userEvent.click(
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-todo-card .aw-button--primary',
      ),
    ),
  )
  const childTodoCompleted = await waitForState(
    () =>
      requests.some(
        ({ url, method }) =>
          method === 'POST' &&
          url === '/api/sessions/child-session/todos/5/resolve',
      ) && !container.querySelector('.chat-todo-card'),
  )
  if (!childTodoCompleted)
    throw new Error('Expected the child to-do to disappear')

  const snapshot = () => ({
    resolutionRequests: requests.filter(({ method }) => method === 'POST'),
    descendantCardVisible: container.querySelector('.chat-todo-card') !== null,
  })
  expect(snapshot()).toEqual({
    resolutionRequests: [
      {
        url: '/api/sessions/child-session/todos/5/resolve',
        method: 'POST',
      },
    ],
    descendantCardVisible: false,
  })
})

it.each([
  { owner: 'own', targetSessionId: session.id, isOwn: true },
  { owner: 'child', targetSessionId: 'child-session', isOwn: false },
])(
  'optimistically removes the $owner proposal and restores its draft on failure',
  async ({ targetSessionId, isOwn }) => {
    const proposalItem: Extract<PendingCard['item'], { type: 'proposal' }> = {
      type: 'proposal',
      seq: 21,
      title: 'Choose the sample retry mode',
      summary: 'Select the retry mode for this sample.',
      options: [
        {
          label: 'Retry once',
          description: null,
          pros: [],
          cons: [],
          recommended: true,
        },
        {
          label: 'Skip the retry',
          description: null,
          pros: [],
          cons: [],
          recommended: false,
        },
      ],
      answer: null,
      resolved: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    }
    const pendingCard: PendingCard = {
      sessionId: targetSessionId,
      sessionTitle: isOwn ? session.title : 'Check the sample retry mode',
      ...(isOwn ? { own: true } : {}),
      item: proposalItem,
    }
    container.style.height = '100dvh'
    let resolvePostResponse: ((response: Response) => void) | undefined
    const pendingPost = new Promise<Response>((resolve) => {
      resolvePostResponse = resolve
    })
    const requests: Array<{ url: string; method: string }> = []
    const fetcher = vi.fn<typeof fetch>((input, init) => {
      const url = requestUrl(input)
      const method = init?.method ?? 'GET'
      requests.push({ url, method })
      if (method === 'POST') return pendingPost
      return Promise.resolve(
        jsonResponse(
          url.split('?')[0]?.endsWith('/messages') === true
            ? messagesResponse(isOwn ? [proposalItem] : [], [], {
                start: 0,
                total: isOwn ? 1 : 0,
                pendingDescendantCards: [pendingCard],
              })
            : actions,
        ),
      )
    })
    vi.stubGlobal('fetch', fetcher)
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />,
      )
    })
    await openPendingCards()
    await act(async () => {
      await userEvent.type(
        requireElement(
          container.querySelector<HTMLTextAreaElement>(
            '.chat-proposal-comment',
          ),
        ),
        'Keep this answer after a failed request.',
      )
    })
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLInputElement>(
          '.chat-proposal-option input',
        ),
      ),
    )
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '.chat-proposal-actions .aw-button--primary',
        ),
      ),
    )
    const removedWhileSending = await waitForState(
      () =>
        requests.some(({ method }) => method === 'POST') &&
        container.querySelector('.pending-cards .chat-proposal-card') === null,
    )
    if (!removedWhileSending)
      throw new Error(
        'Expected the pending proposal to disappear while sending',
      )

    function getOptimisticState() {
      return {
        pendingCardVisible:
          container.querySelector('.pending-cards .chat-proposal-card') !==
          null,
        answeredOwnCardVisible:
          container.querySelector(
            '.conversation-scroll .chat-proposal-card:not([data-answerable])',
          ) !== null,
      }
    }
    expect(getOptimisticState()).toEqual({
      pendingCardVisible: false,
      answeredOwnCardVisible: false,
    })

    if (resolvePostResponse === undefined) {
      throw new Error('Expected the proposal request to be pending')
    }
    const finishPost = resolvePostResponse
    await act(async () => {
      finishPost(jsonResponse({ error: 'Sample request failed.' }, 409))
      await new Promise((resolve) => window.setTimeout(resolve, 0))
    })
    const lineRestored = await waitForState(
      () => container.querySelector('.pending-cards-line') !== null,
    )
    if (!lineRestored) throw new Error('Expected the pending line to return')

    function getRestoredState() {
      return {
        pendingCardVisible:
          container.querySelector('.pending-cards .chat-proposal-card') !==
          null,
        answeredOwnCardVisible:
          container.querySelector(
            '.conversation-scroll .chat-proposal-card:not([data-answerable])',
          ) !== null,
        comment: container.querySelector<HTMLTextAreaElement>(
          '.pending-cards .chat-proposal-comment',
        )?.value,
        errorVisible: container.querySelector('.conversation-error') !== null,
      }
    }

    expect(getRestoredState()).toEqual({
      pendingCardVisible: true,
      answeredOwnCardVisible: false,
      comment: 'Keep this answer after a failed request.',
      errorVisible: true,
    })
  },
)

// Opens a to-do of a child session in the pending cards of its parent, and
// returns the requests made and the command in the to-do.
async function openDescendantTodo(markdown: string) {
  const childTodo: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Update retry strategy',
    item: {
      type: 'todo',
      seq: 5,
      title: 'Check the retry flow',
      detail: markdown,
      folded: false,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  }
  container.style.height = '100dvh'
  const requests: Array<{ url: string; method: string; body?: unknown }> = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    const method = init?.method ?? 'GET'
    const body =
      typeof init?.body === 'string'
        ? (JSON.parse(init.body) as unknown)
        : undefined
    requests.push({ url, method, ...(body === undefined ? {} : { body }) })
    if (url.endsWith('/commands/preview'))
      return Promise.resolve(jsonResponse({ cwd: '/workspace/child' }))
    if (url.endsWith('/commands/execute'))
      return Promise.resolve(jsonResponse({ runId: 'run-1' }))
    if (url.includes('/commands/runs/'))
      return Promise.resolve(
        jsonResponse({
          status: 'finished',
          exitCode: 0,
          succeeded: true,
          timedOut: false,
        }),
      )
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(
      jsonResponse(
        url.split('?')[0]?.endsWith('/messages') === true
          ? messagesResponse([], [], {
              start: 0,
              total: 0,
              pendingDescendantCards: [childTodo],
            })
          : actions,
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await openPendingCards()

  const commandButton = requireElement(
    (await waitForState(() =>
      Boolean(container.querySelector('.chat-todo-detail button')),
    ))
      ? container.querySelector<HTMLButtonElement>('.chat-todo-detail button')
      : null,
  )
  return { requests, commandButton }
}

it('closes only the frame of a command in a pending card with Escape', async () => {
  const { commandButton } = await openDescendantTodo(
    'Check `! printf child-only`.',
  )
  const shown = () => ({
    card: container.querySelector('.chat-todo-detail') !== null,
    frame: document.querySelector('.command-frame') !== null,
    focus: document.activeElement?.textContent,
  })
  const press = (key: string) => act(async () => userEvent.keyboard(key))
  const seen: unknown[] = []
  act(() => {
    commandButton.focus()
  })
  await press('{Escape}')
  seen.push(shown())
  await press('{Enter}')
  seen.push(shown())
  await press('{Escape}')
  seen.push(shown())
  // With the frame closed, the key is the list's again.
  await press('{Escape}')
  seen.push(shown().card)

  const closed = { card: true, frame: false, focus: '! printf child-only' }
  expect(seen).toEqual([
    closed,
    { card: true, frame: true, focus: 'Run' },
    closed,
    false,
  ])
})

it('runs a descendant to-do command in its owning session', async () => {
  const markdown = 'Check `! printf child-only`.'
  const { requests, commandButton } = await openDescendantTodo(markdown)
  await runMessageCommand(commandButton)
  const commandRequestsSent = await waitForState(
    () => requests.filter(({ url }) => url.includes('/commands/')).length === 4,
  )
  if (!commandRequestsSent)
    throw new Error('Expected preview, execution, and result requests')

  const preview = {
    url: '/api/sessions/child-session/commands/preview',
    method: 'POST',
    body: { messageText: markdown, commands: ['printf child-only'] },
  }
  expect(requests.filter(({ url }) => url.includes('/commands/'))).toEqual([
    // When the frame opens, and when Run is pressed.
    preview,
    preview,
    {
      url: '/api/sessions/child-session/commands/execute',
      method: 'POST',
      body: {
        messageText: markdown,
        commands: ['printf child-only'],
        todo: { seq: 5, requiredCommands: [['printf child-only']] },
      },
    },
    {
      url: '/api/sessions/child-session/commands/runs/run-1',
      method: 'GET',
    },
  ])
})

it('shows images attached to a descendant proposal', async () => {
  const imagePath = '/fixture/child-proposal.png'
  const servedImagePath =
    '/api/sessions/child-session/answer-images/fixture-child-image'
  const childProposal: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Prepare the service overview',
    item: {
      type: 'proposal',
      seq: 7,
      title: 'Choose a documentation example',
      summary: `![Service overview](${imagePath})`,
      options: [
        {
          label: 'Use the request flow',
          description: null,
          pros: [],
          cons: [],
          recommended: true,
        },
      ],
      answer: null,
      resolved: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
    imageSources: { [imagePath]: servedImagePath },
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    return Promise.resolve(
      jsonResponse(
        url.split('?')[0]?.endsWith('/messages') === true
          ? messagesResponse([], [], {
              start: 0,
              total: 0,
              hasUnansweredProposal: false,
              pendingDescendantCards: [childProposal],
            })
          : actions,
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await openPendingCards()

  const imageReady = await waitForState(
    () =>
      container
        .querySelector<HTMLImageElement>('.chat-proposal-card img')
        ?.getAttribute('src') === servedImagePath,
  )
  if (!imageReady) throw new Error('Expected the descendant image to be served')

  const snapshot = () => ({
    image: {
      alt: container
        .querySelector<HTMLImageElement>('.chat-proposal-card img')
        ?.getAttribute('alt'),
      src: container
        .querySelector<HTMLImageElement>('.chat-proposal-card img')
        ?.getAttribute('src'),
    },
  })
  expect(snapshot()).toEqual({
    image: { alt: 'Service overview', src: servedImagePath },
  })
})

it('keeps descendant cards after async actions without counting them as messages', async () => {
  const childProposal: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Sample child session',
    item: {
      type: 'proposal',
      seq: 7,
      title: 'Choose a sample option',
      summary: null,
      options: [
        {
          label: 'Continue',
          description: null,
          pros: [],
          cons: [],
          recommended: false,
        },
      ],
      answer: null,
      resolved: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    return Promise.resolve(
      jsonResponse(
        url.split('?')[0]?.endsWith('/messages') === true
          ? messagesResponse([], [], {
              start: 0,
              total: 0,
              hasUnansweredProposal: false,
              pendingDescendantCards: [childProposal],
            })
          : actions,
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  function TimelineActionStarter() {
    const feedback = useOptionalAsyncActionFeedback()
    return (
      <button
        type="button"
        onClick={() => {
          feedback?.start({
            kind: 'merge',
            sessionId: session.id,
            sessionTitle: session.title,
            pullRequestNumber: 12345,
            run: () => Promise.resolve({ status: 'merged' as const }),
          })
        }}
      >
        Start async action
      </button>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <TimelineActionStarter />
        <ConversationPane
          session={session}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </AsyncActionFeedbackProvider>,
    )
  })
  await openPendingCards()
  const descendantReady = await waitForState(
    () => container.querySelector('.chat-proposal-card') !== null,
  )
  if (!descendantReady) throw new Error('Expected the descendant proposal')
  await userEvent.click(
    requireElement(
      [...container.querySelectorAll<HTMLButtonElement>('button')].find(
        (button) => button.textContent === 'Start async action',
      ) ?? null,
    ),
  )
  const actionReady = await waitForState(
    () => container.querySelector('.async-action-item--line') !== null,
  )
  if (!actionReady) throw new Error('Expected the async action')

  const snapshot = () => {
    const action = requireElement(
      container.querySelector('.async-action-item--line'),
    )
    const proposalCard = requireElement(
      container.querySelector('.chat-proposal-card'),
    )
    return {
      asyncActionBeforeDescendant: Boolean(
        action.compareDocumentPosition(proposalCard) &
        Node.DOCUMENT_POSITION_FOLLOWING,
      ),
      emptyConversationState:
        container.querySelector('.conversation-status')?.textContent ?? null,
      descendantProposalCount: container.querySelectorAll('.chat-proposal-card')
        .length,
    }
  }
  expect(snapshot()).toEqual({
    asyncActionBeforeDescendant: true,
    emptyConversationState: 'No messages yet.',
    descendantProposalCount: 1,
  })
})

it('keeps the generic composer placeholder when only a descendant proposal is pending', async () => {
  const childProposal: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Sample child session',
    item: {
      type: 'proposal',
      seq: 7,
      title: 'Choose a sample option',
      summary: null,
      options: [
        {
          label: 'Continue',
          description: null,
          pros: [],
          cons: [],
          recommended: false,
        },
      ],
      answer: null,
      resolved: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    return Promise.resolve(
      jsonResponse(
        url.split('?')[0]?.endsWith('/messages') === true
          ? messagesResponse([], [], {
              start: 0,
              total: 0,
              hasUnansweredProposal: false,
              pendingDescendantCards: [childProposal],
            })
          : actions,
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })

  const descendantReady = await waitForState(
    () => container.querySelector('.pending-cards-line') !== null,
  )
  if (!descendantReady) throw new Error('Expected the pending cards line')

  const snapshot = () => ({
    composerPlaceholder: container
      .querySelector<HTMLTextAreaElement>(
        'form.conversation-composer:not(.chat-question-composer) textarea',
      )
      ?.getAttribute('placeholder'),
    proposalInConversation:
      container.querySelector('.chat-proposal-card') !== null,
  })
  expect(snapshot()).toEqual({
    composerPlaceholder: 'Message session',
    proposalInConversation: false,
  })
})

it('posts a todo rejection to its resolution route with the comment', async () => {
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:todo-action-image')
  const todo: ChatItem = {
    type: 'todo',
    seq: 4,
    title: 'Check the page on a phone',
    detail: 'Confirm the action remains visible.',
    completed: false,
    resolution: null,
    comment: null,
  }
  const rejectedTodo: ChatItem = {
    ...todo,
    completed: true,
    resolution: 'rejected',
    comment: 'The page is readable.',
  }
  const requests: Array<{
    url: string
    method: string
    body: string | null
  }> = []
  let completed = false
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    const method = init?.method ?? 'GET'
    requests.push({
      url,
      method,
      body: typeof init?.body === 'string' ? init.body : null,
    })
    if (method === 'POST') completed = true
    return Promise.resolve(
      method === 'POST'
        ? new Response(null, { status: 204 })
        : url.split('?')[0]?.endsWith('/messages') === true
          ? jsonResponse(messagesResponse([completed ? rejectedTodo : todo]))
          : jsonResponse(actions),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  expect(
    await waitForState(
      () => container.querySelector('.chat-todo-card') !== null,
    ),
  ).toBe(true)

  setTextareaValue(
    requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
    ),
    'The page is readable.',
  )
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  const paste = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(paste, 'clipboardData', {
    value: {
      files: [new File(['image'], 'screen.png', { type: 'image/png' })],
    },
  })
  await act(async () => {
    comment.dispatchEvent(paste)
    await new Promise((resolve) => window.setTimeout(resolve, 10))
  })
  await waitForState(
    () => container.querySelector('.attachment-preview-item img') !== null,
  )
  act(() => {
    requireElement(
      container
        .querySelectorAll<HTMLButtonElement>('.chat-todo-footer button')
        .item(1),
    ).click()
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.chat-todo-completed-comment')?.textContent ===
          'The page is readable.' &&
        container.querySelector('.chat-todo-comment') === null,
    ),
  ).toBe(true)

  expect(requests.filter((request) => request.method === 'POST')).toEqual([
    {
      url: '/api/sessions/sample-session/todos/4/resolve',
      method: 'POST',
      body: '{"resolution":"rejected","comment":"The page is readable.","expectedTitle":"Check the page on a phone","expectedDetail":"Confirm the action remains visible.","attachments":[{"name":"screen.png","mimeType":"image/png","size":5,"data":"aW1hZ2U="}]}',
    },
  ])
})

it('accepts a subagent report without a description from the messages endpoint', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse([
          {
            type: 'subagent_report',
            agent_id: 'fixture-agent-id',
            agent_name: 'general-purpose',
            text: 'The fictional task is complete.',
          },
        ]),
      ),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 6; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    summary: container.querySelector('.chat-tool-summary summary')?.textContent,
    body: container.querySelector('.chat-tool-summary .markdown-message')
      ?.textContent,
    open: container.querySelector('.chat-tool-summary')?.hasAttribute('open'),
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    summary: 'general-purpose',
    body: 'The fictional task is complete.',
    open: false,
    alert: null,
  })
})

it('shows elapsed time while the session is working without an active tool', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    { ...session, category: 'in_progress', elapsedSeconds: 92 },
    undefined,
    [],
  )

  const snapshot = () => ({
    workingStatus: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    message: container.querySelector('.conversation-status')?.textContent,
  })

  expect(snapshot()).toEqual({
    workingStatus: 'Working · 1m 32s',
    message: 'No messages yet.',
  })
})

it('shows the agent status reason while the stopped session is waiting', () => {
  renderView(vi.fn().mockResolvedValue(true), {
    ...session,
    category: 'waiting',
    activityStatus: 'waiting',
    waitingReason: 'waiting for an external build',
  })

  const snapshot = () => ({
    status: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    detail: container.querySelector('.conversation-status-band-inline-detail')
      ?.textContent,
    waitingHourglassVisible:
      container.querySelector(
        '.conversation-status-band--waiting .conversation-status-band-hourglass',
      ) !== null,
  })

  expect(snapshot()).toEqual({
    status: 'Waiting',
    detail: 'waiting for an external build',
    waitingHourglassVisible: true,
  })
})

it.each([
  {
    kind: 'question',
    sessionKind: 'Question' as const,
    label: 'Question',
    messages: [
      question,
      {
        ...question,
        requestId: 'ask-request-answered',
        questions: [{ ...questionPrompt, answer: 'Window A' }],
      },
      {
        ...question,
        requestId: 'ask-request-cancelled',
        cancelled: true,
        questions: [{ ...questionPrompt, answer: null }],
      },
    ],
    selector: '.chat-question-card[data-has-unanswered-question="true"]',
  },
  {
    kind: 'permission',
    sessionKind: 'Approve' as const,
    label: 'Permission',
    messages: [permission, permissionDenied],
    selector: '.chat-permission-card:not(.chat-permission-denied-card)',
  },
  {
    kind: 'plan',
    sessionKind: 'Plan' as const,
    label: 'Plan',
    messages: [permission, permissionDenied],
    selector: '.chat-permission-card:not(.chat-permission-denied-card)',
  },
])(
  'scrolls to the pending $kind card from its status row',
  async ({ sessionKind, label, messages, selector }) => {
    renderView(
      vi.fn().mockResolvedValue(true),
      {
        ...session,
        category: 'needs_action',
        kind: sessionKind,
      },
      undefined,
      messages,
    )
    const card = requireElement(container.querySelector<HTMLElement>(selector))
    const scrollIntoView = vi
      .spyOn(HTMLElement.prototype, 'scrollIntoView')
      .mockImplementation(() => undefined)
    const toggle = requireElement(
      container.querySelector<HTMLButtonElement>(
        '.conversation-status-band-toggle',
      ),
    )

    await act(async () => userEvent.click(toggle))

    const snapshot = () => ({
      label: container.querySelector('.conversation-status-band-label')
        ?.textContent,
      scrollTargets: scrollIntoView.mock.contexts,
      scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
      arrow: container.querySelector('.conversation-status-band-chevron')
        ?.textContent,
    })
    expect(snapshot()).toEqual({
      label,
      scrollTargets: [card],
      scrollOptions: [{ behavior: 'smooth', block: 'center' }],
      arrow: '↑',
    })
  },
)

it('shows elapsed time for a waiting background task', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    {
      ...session,
      category: 'waiting',
      activityStatus: 'stopped',
      waitingForBackgroundTasks: true,
    },
    undefined,
    [],
    actions,
    false,
    [
      {
        id: 'fixture-background-task',
        description: 'Check the sample build',
        elapsedSeconds: 42,
        kind: 'background_task',
      },
    ],
  )

  const snapshot = () => ({
    status: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    detail: container.querySelector('.conversation-status-band-inline-detail')
      ?.textContent,
    waitingHourglassVisible:
      container.querySelector(
        '.conversation-status-band--background-tasks .conversation-status-band-hourglass',
      ) !== null,
  })

  expect(snapshot()).toEqual({
    status: 'Background tasks (1)',
    detail: 'Check the sample build · 42s',
    waitingHourglassVisible: true,
  })
})

it('shows background task descriptions and elapsed times on mobile', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    {
      ...session,
      category: 'waiting',
      activityStatus: 'stopped',
      waitingForBackgroundTasks: true,
      elapsedSeconds: 92,
    },
    undefined,
    [],
    actions,
    true,
    [
      {
        id: 'fixture-task-one',
        description: 'Watch the build pipeline',
        elapsedSeconds: 128,
        kind: 'background_task',
      },
      {
        id: 'fixture-task-two',
        description: 'Review the generated report',
        elapsedSeconds: 43,
        kind: 'background_task',
      },
    ],
  )

  const toggle = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.conversation-status-band-toggle',
    ),
  )
  const band = requireElement(
    container.querySelector<HTMLElement>('.conversation-status-band'),
  )
  const compactSnapshot = () => ({
    height: Math.round(band.getBoundingClientRect().height),
    padding: getComputedStyle(band).padding,
  })
  expect(compactSnapshot()).toEqual({ height: 44, padding: '0px' })
  act(() => {
    toggle.click()
  })

  const snapshot = () => ({
    status: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    expanded: toggle.getAttribute('aria-expanded'),
    tasks: Array.from(
      container.querySelectorAll('.conversation-status-band-expanded p'),
      (item) => item.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    status: 'Background tasks (2)',
    expanded: 'true',
    tasks: [
      'Watch the build pipeline · 2m 8s',
      'Review the generated report · 43s',
    ],
  })
})

it('shows compacting progress instead of stale tool details', () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2030-05-02T14:14:32.000Z'))
  renderView(
    vi.fn().mockResolvedValue(true),
    {
      ...session,
      compactingStartedAt: '2030-05-02T14:13:00.000Z',
      compactionEstimateSeconds: 120,
      elapsedSeconds: 92,
    },
    undefined,
    [
      {
        type: 'tool_in_progress',
        tool: 'exec',
        target: 'cargo test --manifest-path fixture/Cargo.toml',
      },
    ],
  )

  expect(getCompactingStatusSnapshot()).toEqual({
    workingStatus: 'Compacting · 1m 32s',
    detail: '/ ~2m',
    inProgressItems: 0,
  })
})

it('shows an active tool while a working session is marked as compacting', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    {
      ...session,
      category: 'in_progress',
      activityStatus: 'working',
      compactingStartedAt: '2030-05-02T14:13:00.000Z',
      elapsedSeconds: 92,
    },
    undefined,
    [
      {
        type: 'tool_in_progress',
        tool: 'exec',
        target: 'cargo check --package fixture',
      },
    ],
  )

  expect(getCompactingStatusSnapshot()).toEqual({
    workingStatus: 'Working · 1m 32s',
    detail: 'Bash  cargo check --package fixture',
    inProgressItems: 0,
  })
})

it('shows an active tool and hides it from the completed conversation', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    { ...session, category: 'in_progress', elapsedSeconds: 92 },
    undefined,
    [
      {
        type: 'tool_summary',
        summary: '1 action',
      },
      {
        type: 'tool_in_progress',
        tool: 'exec',
        target: 'cargo test --manifest-path fixture/Cargo.toml',
      },
    ],
    actions,
    true,
  )

  const snapshot = () => ({
    workingStatus: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    activeTool: container.querySelector(
      '.conversation-status-band-inline-detail',
    )?.textContent,
    toolSummary:
      container.querySelector('.chat-tool-summary')?.textContent ?? null,
    inProgressItems: container.querySelectorAll('.tool-in-progress').length,
  })

  expect(snapshot()).toEqual({
    workingStatus: 'Working · 1m 32s',
    activeTool: 'Bash  cargo test --manifest-path fixture/Cargo.toml',
    toolSummary: '1 action',
    inProgressItems: 0,
  })
})

it('hides working status when the session is done', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    { ...session, category: 'done', elapsedSeconds: 92 },
    undefined,
    [
      {
        type: 'tool_in_progress',
        tool: 'exec',
        target: 'cargo test',
      },
    ],
  )

  const snapshot = () => ({
    workingStatus: container.querySelector('.conversation-status-band'),
    toolSummary:
      container.querySelector('.chat-tool-summary summary')?.textContent ??
      null,
    operations: Array.from(
      container.querySelectorAll('.chat-tool-operations li'),
    ).map((operation) => operation.textContent),
  })

  expect(snapshot()).toEqual({
    workingStatus: null,
    toolSummary: '1 action',
    operations: ['execcargo test✓'],
  })
})

it('keeps background tasks visible while the session waits for input', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    { ...session, category: 'needs_action', kind: 'Stopped' },
    undefined,
    [],
    actions,
    true,
    [
      {
        id: 'fixture-task-one',
        description: 'Watch the build pipeline',
        elapsedSeconds: 128,
        kind: 'background_task',
      },
    ],
  )

  const toggle = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.conversation-status-band-toggle',
    ),
  )
  const snapshot = () => ({
    status: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    stoppedSquareVisible:
      container.querySelector(
        '.conversation-status-band--stopped .conversation-status-band-dot--needs-action',
      ) !== null,
    backgroundTasks: container.querySelector('.conversation-status-band-counts')
      ?.textContent,
    expanded: toggle.getAttribute('aria-expanded'),
  })

  expect(snapshot()).toEqual({
    status: 'Stopped',
    stoppedSquareVisible: true,
    backgroundTasks: 'Background tasks (1)',
    expanded: 'false',
  })
  act(() => {
    toggle.click()
  })
  expect(
    Array.from(
      container.querySelectorAll(
        '[aria-label="Full status details"] :is(p, li)',
      ),
      (detail) => detail.textContent,
    ),
  ).toEqual(['Background tasks (1)', 'Watch the build pipeline·2m 8s'])
})

it('accepts classified messages and the active tool from messages endpoint', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(
          [
            {
              type: 'peer',
              direction: 'from',
              session_id: 'fixture-peer-session',
              session_title: 'Fixture peer session',
              content: [
                { type: 'text', text: 'A fictional peer update.' },
                {
                  type: 'image',
                  source: '/api/images/fixture-peer-image.png',
                  available: true,
                },
                { type: 'file', name: 'fixture-peer-layout.html' },
              ],
            },
            {
              type: 'event',
              kind: 'armyknife',
              text: 'A fictional event was blocked.',
              failed: true,
            },
            {
              type: 'tool_in_progress',
              tool: 'exec',
              target: 'cargo test',
            },
          ],
          [
            {
              id: 'fixture-task-one',
              description: 'Watch the build pipeline',
              elapsedSeconds: 128,
              kind: 'background_task',
            },
          ],
        ),
      ),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        message: true,
        answerQuestion: false,
        interrupt: false,
        openInTerminal: false,
        rewind: false,
      }),
    )
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, category: 'in_progress', elapsedSeconds: 30 }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        isMobile
      />,
    )
  })
  expect(
    await waitForState(
      () => container.querySelector('.chat-peer-toggle') !== null,
    ),
  ).toBe(true)
  act(() => {
    container.querySelector<HTMLButtonElement>('.chat-peer-toggle')?.click()
  })

  const snapshot = () => ({
    workingStatus: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    activeTool: container.querySelector(
      '.conversation-status-band-inline-detail',
    )?.textContent,
    peerMessage: container.querySelector('.chat-peer-message')?.textContent,
    peerImage: container
      .querySelector<HTMLImageElement>('.chat-peer-message img')
      ?.getAttribute('src'),
    peerFile: container.querySelector('.chat-peer-file')?.textContent,
    event: Array.from(
      container.querySelectorAll<HTMLElement>('.chat-event'),
      (element) => ({
        text: element.textContent,
        failed: element.getAttribute('data-failed'),
      }),
    ),
    backgroundTasks: container.querySelector(
      '.conversation-status-band-tasks summary',
    )?.textContent,
  })
  expect(snapshot()).toEqual({
    workingStatus: 'Working · 30s',
    activeTool: 'Bash  cargo test',
    peerMessage:
      'FromFixture peer sessionA fictional peer update.▾A fictional peer update.fixture-peer-layout.html',
    peerImage: '/api/images/fixture-peer-image.png',
    peerFile: 'fixture-peer-layout.html',
    event: [{ text: 'A fictional event was blocked.', failed: 'true' }],
    backgroundTasks: undefined,
  })
})

it('shows running tasks in the desktop session info and keeps one dot per task', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(
          [],
          [
            {
              id: 'fixture-agent-task',
              description: 'Inspect the fictional module',
              elapsedSeconds: 7_200,
              kind: 'subagent',
              agentType: 'FixtureExplorer',
            },
            {
              id: 'fixture-shell-task',
              description: 'cargo test -p fictional-crate',
              elapsedSeconds: 7_200,
              kind: 'background_task',
            },
          ],
        ),
      ),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderPane = (sessionInfoOpen: boolean) => {
    act(() => {
      root?.render(
        <ConversationPane
          session={{
            ...session,
            category: 'needs_action',
            kind: 'Stopped',
            elapsedSeconds: 30,
          }}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
          sessionInfoOpen={sessionInfoOpen}
        />,
      )
    })
  }
  renderPane(true)
  await act(async () => {
    for (let index = 0; index < 6; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    sections: sessionInfoHeadings(),
    titles: Array.from(
      container.querySelectorAll(
        '.running-tasks-panel .session-info-row-title',
      ),
      (title) => title.getAttribute('title'),
    ),
    tasks: Array.from(
      container.querySelectorAll('.running-tasks-panel li'),
      (task) => task.textContent,
    ),
    workingStatus: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    backgroundTaskCount: container.querySelector(
      '.conversation-status-band-counts',
    )?.textContent,
    legacyTaskList:
      container.querySelector('.conversation-status-band-tasks') !== null,
  })
  const open = snapshot()
  renderPane(false)

  const result = () => ({
    open,
    closedDots: Array.from(
      container.querySelectorAll('.session-info-dot-group'),
      (group) => group.getAttribute('aria-label'),
    ),
  })
  expect(result()).toEqual({
    open: {
      sections: ['Running 2'],
      titles: [
        'FixtureExplorer: Inspect the fictional module',
        'cargo test -p fictional-crate',
      ],
      tasks: [
        'Inspect the fictional module2h 0m',
        'cargo test -p fictional-crate2h 0m',
      ],
      workingStatus: 'Stopped',
      backgroundTaskCount: 'Background tasks (1)·Subagents (1)',
      legacyTaskList: false,
    },
    closedDots: ['Running 2'],
  })
})

it('updates running task elapsed time from the loaded conversation timestamp', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(
            [],
            [
              {
                id: 'fixture-background-task',
                description: 'Build the sample bundle',
                elapsedSeconds: 61,
                kind: 'background_task',
              },
            ],
          ),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, category: 'needs_action' }}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 6; index += 1) await Promise.resolve()
  })
  const before = container.querySelector(
    '.running-tasks-panel .session-info-row-meta',
  )?.textContent

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const snapshot = () => ({
    before,
    after: container.querySelector(
      '.running-tasks-panel .session-info-row-meta',
    )?.textContent,
  })
  expect(snapshot()).toEqual({ before: '1m 1s', after: '1m 2s' })
})

it('keeps web UIs out of the session info and unopened by default', () => {
  const runningTask: BackgroundTask = {
    id: 'fixture-running-subagent',
    description: 'Inspect the synthetic module',
    elapsedSeconds: 7,
    kind: 'subagent',
    agentType: 'FixtureExplorer',
  }
  function SessionInfoHarness() {
    const panels = useConversationPanels({
      session: {
        ...session,
        category: 'needs_action',
        kind: 'Review',
        webUis: [
          {
            name: 'Design editor',
            url: 'http://127.0.0.1:5000/design/sample/',
          },
        ],
      },
      backgroundTasks: [runningTask],
      sessionInfoOpen: true,
      onAction: () => Promise.resolve(true),
    })
    return panels.sessionInfo
  }
  root = createRoot(container)
  act(() => {
    root?.render(<SessionInfoHarness />)
  })

  const snapshot = () => ({
    sections: sessionInfoHeadings(),
    webUiPane: container.querySelector('.web-ui-pane') !== null,
    iframe: container.querySelector('iframe')?.getAttribute('src') ?? null,
  })
  expect(snapshot()).toEqual({
    sections: ['Running 1'],
    webUiPane: false,
    iframe: null,
  })
})

it('opens a registered deep link in the session web UI tab', async () => {
  const webUi = {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/',
  }
  const message: ChatItem = {
    type: 'assistant',
    text: '[canvas page](http://localhost:43123/studio/pages/sample#page-fakehash)',
  }
  const messages: ChatItem[] = [
    { type: 'user', text: 'First message.' },
    { type: 'user', text: 'Second message.' },
    message,
  ]
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) => {
      const url = requestUrl(input)
      if (url.endsWith('/messages?limit=100')) {
        return Promise.resolve(jsonResponse(messagesResponse(messages)))
      }
      if (url.endsWith('/actions')) {
        return Promise.resolve(jsonResponse(actions))
      }
      return Promise.resolve(jsonResponse({}))
    }),
  )
  function ConversationHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <ConversationPane
        session={{ ...session, webUis: [webUi] }}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={() => {
          setSessionInfoOpen((open) => !open)
        }}
        onCloseSessionInfo={() => {
          setSessionInfoOpen(false)
        }}
      />
    )
  }

  root = createRoot(container)
  act(() => root?.render(<ConversationHarness />))
  await waitForState(
    () => container.querySelector('.markdown-web-ui-link a') !== null,
  )
  const composer = requireElement(
    container.querySelector<HTMLTextAreaElement>(
      '.conversation-composer textarea',
    ),
  )
  await act(async () => {
    await userEvent.clear(composer)
    await userEvent.type(composer, 'Keep this reply')
  })
  const link = requireElement(
    container.querySelector<HTMLAnchorElement>('.markdown-web-ui-link a'),
  )
  await act(async () => userEvent.click(link))
  const iframe = requireElement(
    container.querySelector<HTMLIFrameElement>('iframe'),
  )
  const scrollContainer = requireElement(
    container.querySelector<HTMLElement>('.conversation-scroll'),
  )
  const ownMessages = Array.from(
    container.querySelectorAll<HTMLElement>('[data-own-message="true"]'),
  )
  const scrollIntoView = vi
    .spyOn(HTMLElement.prototype, 'scrollIntoView')
    .mockImplementation(() => undefined)
  mockConversationMessageBounds(scrollContainer, ownMessages, [
    { top: 120, height: 30 },
    { top: 180, height: 30 },
  ])
  const hiddenConversationArrow = dispatchKeyInAct(window, 'ArrowDown', {
    altKey: true,
  })
  const hiddenConversationScrollTargets = [...scrollIntoView.mock.contexts]
  await act(async () => {
    await userEvent.click(
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
          (tab) => tab.textContent === 'Conversation',
        ) ?? null,
      ),
    )
  })
  const selectedText = container.querySelector(
    '.chat-assistant-message .markdown-web-ui-link a',
  )?.firstChild
  if (selectedText === null || selectedText === undefined) {
    throw new Error('Expected the web UI link text')
  }
  const selectionRange = document.createRange()
  selectionRange.selectNodeContents(selectedText)
  act(() => {
    const selection = window.getSelection()
    selection?.removeAllRanges()
    selection?.addRange(selectionRange)
    document.dispatchEvent(new Event('selectionchange'))
  })
  const selectionReplyWhileConversation =
    container.querySelector('.conversation-selection-reply') !== null
  const webUiTab = requireElement(
    [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
      (tab) => tab.textContent === 'Canvas editor',
    ) ?? null,
  )
  act(() => {
    webUiTab.click()
  })
  const selectionReplyAfterLeavingConversation =
    container.querySelector('.conversation-selection-reply') !== null
  const conversationTab = requireElement(
    [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
      (tab) => tab.textContent === 'Conversation',
    ) ?? null,
  )
  act(() => {
    conversationTab.click()
  })
  const webUiPanelAriaHidden = iframe
    .closest('.session-view-panel-content')
    ?.getAttribute('aria-hidden')
  const retainedComposer = requireElement(
    container.querySelector<HTMLTextAreaElement>(
      '.conversation-composer textarea',
    ),
  )
  const optionDigitTwo = new KeyboardEvent('keydown', {
    key: '™',
    code: 'Digit2',
    altKey: true,
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    retainedComposer.dispatchEvent(optionDigitTwo)
  })

  const snapshot = () => ({
    sessionInfo: container.querySelector('.session-info') !== null,
    selectedTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    iframe: container.querySelector('iframe')?.getAttribute('src') ?? null,
    retainedFrame: container.querySelector('iframe') === iframe,
    composerDraft: retainedComposer.value,
    hiddenConversationArrowPreventedDefault:
      hiddenConversationArrow.defaultPrevented,
    hiddenConversationScrollTargets,
    selectionReplyWhileConversation,
    selectionReplyAfterLeavingConversation,
    webUiPanelAriaHidden,
    keyboardPreventedDefault: optionDigitTwo.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    sessionInfo: false,
    selectedTab: 'Canvas editor',
    iframe: 'http://localhost:43123/studio/pages/sample#page-fakehash',
    retainedFrame: true,
    composerDraft: 'Keep this reply',
    hiddenConversationArrowPreventedDefault: false,
    hiddenConversationScrollTargets: [],
    selectionReplyWhileConversation: true,
    selectionReplyAfterLeavingConversation: false,
    webUiPanelAriaHidden: 'true',
    keyboardPreventedDefault: true,
  })
})

it('opens the session info from the dot column', () => {
  const onToggleSessionInfo = vi.fn<() => void>()
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    () => undefined,
    [question],
    actions,
    false,
    [],
    [],
    false,
    onToggleSessionInfo,
  )
  const dots = requireElement(
    container.querySelector<HTMLButtonElement>('.session-info-dots'),
  )
  act(() => {
    dots.click()
  })

  const snapshot = () => ({
    label: dots.getAttribute('aria-label'),
    shortcut: dots.getAttribute('aria-keyshortcuts'),
    calls: onToggleSessionInfo.mock.calls,
  })
  expect(snapshot()).toEqual({
    label: 'Session info',
    shortcut: 'Meta+.',
    calls: [[]],
  })
})

it('toggles Starred from the header', () => {
  const onToggleToday = vi.fn<(isToday: boolean) => void>()
  renderView(
    vi.fn(() => Promise.resolve(true)),
    {
      ...session,
    },
    undefined,
    [],
    actions,
    false,
    [],
    [],
    false,
    undefined,
    undefined,
    { isToday: false, onToggleToday },
  )
  const toggle = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-today-toggle'),
  )
  act(() => {
    toggle.click()
  })

  const snapshot = () => ({
    label: toggle.getAttribute('aria-label'),
    icon: toggle.textContent,
    pressed: toggle.getAttribute('aria-pressed'),
    title: toggle.getAttribute('title'),
    calls: onToggleToday.mock.calls,
  })
  expect(snapshot()).toEqual({
    label: 'Add to Starred',
    icon: '☆',
    pressed: 'false',
    title: 'Add to Starred',
    calls: [[true]],
  })
})

it('removes a session from Starred from the desktop header', () => {
  const onToggleToday = vi.fn<(isToday: boolean) => void>()
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [],
    actions,
    false,
    [],
    [],
    false,
    undefined,
    undefined,
    { isToday: true, onToggleToday },
  )
  const toggle = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-today-toggle'),
  )
  act(() => {
    toggle.click()
  })

  const snapshot = () => ({
    label: toggle.getAttribute('aria-label'),
    pressed: toggle.getAttribute('aria-pressed'),
    title: toggle.getAttribute('title'),
    calls: onToggleToday.mock.calls,
  })
  expect(snapshot()).toEqual({
    label: 'Remove from Starred',
    pressed: 'true',
    title: 'Remove from Starred',
    calls: [[false]],
  })
})

it('opens and closes the session info sheet over the mobile conversation', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const pullRequests = [
    {
      number: 42,
      state: 'Open' as const,
      owner: 'example-org',
      repo: 'example-service',
      title: 'Allow a bounded retry policy',
      headSha: 'fixture-retry-head',
      ciState: 'Successful' as const,
      isCurrentBranch: true,
    },
    {
      number: 43,
      state: 'Open' as const,
      owner: 'example-org',
      repo: 'example-infra',
      title: 'Record retry outcomes',
      headSha: 'fixture-metrics-head',
      ciState: 'Failed' as const,
      isCurrentBranch: false,
    },
  ]
  const sessionWithPullRequests: Session = {
    ...session,
    pullRequest: pullRequests[0] ?? null,
    pullRequests,
  }
  vi.stubGlobal(
    'fetch',
    vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(jsonResponse(messagesResponse([])))
      .mockResolvedValueOnce(jsonResponse(actions)),
  )
  function ToggleHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <ConversationPane
        session={sessionWithPullRequests}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        isMobile
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={() => {
          setSessionInfoOpen((open) => !open)
        }}
        onCloseSessionInfo={() => {
          setSessionInfoOpen(false)
        }}
      />
    )
  }
  root = createRoot(container)
  act(() => root?.render(<ToggleHarness />))
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const toggle = requireElement(
    container.querySelector<HTMLButtonElement>('.session-heading-info-button'),
  )
  toggle.focus()
  act(() => {
    toggle.click()
  })

  const opened = {
    sheetFocused:
      document.activeElement === container.querySelector('.session-info-sheet'),
    sections: sessionInfoHeadings(),
    pullRequestRows: Array.from(
      container.querySelectorAll('.session-info-sheet .session-pr-rows li'),
      (row) => ({
        title: row.querySelector('.session-info-row-title')?.textContent,
        action: row.querySelector('.pr-merge-entry')?.textContent,
      }),
    ),
  }
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.session-info-sheet [aria-label="Close session info"]',
      ),
    ).click()
  })
  const closed = {
    sheet: container.querySelector('.session-info-sheet') !== null,
    conversation: container.querySelector('.conversation-pane') !== null,
    focusRestored: document.activeElement === toggle,
  }

  const snapshot = () => ({ opened, closed })
  expect(snapshot()).toEqual({
    opened: {
      sheetFocused: true,
      sections: ['Pull requests 2'],
      pullRequestRows: [
        { title: '#42 Allow a bounded retry policy', action: 'Merge' },
        { title: '#43 Record retry outcomes', action: 'CI failing' },
      ],
    },
    closed: { sheet: false, conversation: true, focusRestored: true },
  })
})

it('marks phone navigation after an Activity action fails', async () => {
  function FailureHarness() {
    const startAsyncAction = useAsyncActionStarter(() => undefined)
    return (
      <>
        <button
          className="create-failed-activity-action"
          type="button"
          onClick={() => {
            startAsyncAction({
              kind: 'command',
              sessionId: session.id,
              sessionTitle: session.title,
              command: 'run fixture action',
              run: () =>
                Promise.resolve({
                  status: 'commandFailed',
                  exitCode: 1,
                  error: 'The fixture action failed.',
                }),
            })
          }}
        >
          Create failed Activity action
        </button>
        <ConversationPaneView
          session={session}
          messages={[]}
          start={0}
          actions={actions}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
          isMobile
        />
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <FailureHarness />
      </AsyncActionFeedbackProvider>,
    )
  })
  const createFailedAction = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.create-failed-activity-action',
    ),
  )
  await act(async () => userEvent.click(createFailedAction))
  expect(
    await waitForState(
      () =>
        container
          .querySelector<HTMLButtonElement>('.mobile-conversation-nav-toggle')
          ?.getAttribute('aria-label') ===
        'Open navigation, Activity has a failure',
    ),
  ).toBe(true)

  const navigationButton = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.mobile-conversation-nav-toggle',
    ),
  )
  const snapshot = () => ({
    label: navigationButton.getAttribute('aria-label'),
    failureMark:
      navigationButton.querySelector('.mobile-conversation-nav-failure') !==
      null,
  })
  expect(snapshot()).toEqual({
    label: 'Open navigation, Activity has a failure',
    failureMark: true,
  })
})

it('omits the paused badge from the conversation header', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    { ...session, category: 'done', kind: null, isPaused: true },
    undefined,
    [],
    null,
  )

  const snapshot = () => ({
    title: container.querySelector('.conversation-header h1')?.textContent,
    pausedBadge:
      container.querySelector('.conversation-header [data-slot="chip"]') !==
      null,
  })
  expect(snapshot()).toEqual({
    title: 'Choose a retry policy',
    pausedBadge: false,
  })
})

it('omits the paused badge from the mobile conversation header', () => {
  renderView(
    vi.fn().mockResolvedValue(true),
    { ...session, category: 'done', kind: null, isPaused: true },
    undefined,
    [],
    null,
    true,
  )

  const snapshot = () => ({
    mobile: container
      .querySelector('.conversation-pane')
      ?.getAttribute('data-mobile'),
    title: container.querySelector('.mobile-conversation-title h1')
      ?.textContent,
    pausedBadge:
      container.querySelector(
        '.mobile-conversation-title [data-slot="chip"]',
      ) !== null,
  })
  expect(snapshot()).toEqual({
    mobile: 'true',
    title: 'Choose a retry policy',
    pausedBadge: false,
  })
})

it.each([
  {
    description: 'desktop has a worktree branch',
    isMobile: false,
    branch: 'feature/queue-recovery',
    expectedBranch: 'feature/queue-recovery',
  },
  {
    description: 'desktop has no branch',
    isMobile: false,
    branch: null,
    expectedBranch: null,
  },
])(
  'shows the branch only when $description',
  ({ branch, expectedBranch, isMobile }) => {
    renderView(
      vi.fn().mockResolvedValue(true),
      { ...session, branch },
      undefined,
      [],
      actions,
      isMobile,
    )

    const snapshot = () =>
      container.querySelector('.conversation-context-line .session-branch')
        ?.textContent ?? null
    expect(snapshot()).toBe(expectedBranch)
  },
)

it('opens the worktree path after a touch long press and release', () => {
  vi.useFakeTimers()
  const trigger = renderWorktreePathBranch(
    '/workspace/sample/project/.worktrees/queue-recovery',
  )

  act(() => {
    trigger.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerType: 'touch',
      }),
    )
    vi.advanceTimersByTime(500)
    trigger.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        pointerType: 'touch',
      }),
    )
    trigger.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })

  const snapshot = () => ({
    lines: Array.from(
      document.body.querySelector('.conversation-worktree-path-popup')
        ?.children ?? [],
      (line) => line.textContent,
    ),
    branchTitle:
      trigger.querySelector('.session-branch')?.getAttribute('title') ?? null,
  })
  expect(snapshot()).toEqual({
    lines: [
      'example/service · feature/queue-recovery',
      '/workspace/sample/project/.worktrees/queue-recovery',
    ],
    branchTitle: null,
  })
})

it('cancels the worktree path popup when touch ends before a long press', () => {
  vi.useFakeTimers()
  const trigger = renderWorktreePathBranch(
    '/workspace/sample/project/.worktrees/queue-recovery',
  )

  act(() => {
    trigger.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerType: 'touch',
      }),
    )
    vi.advanceTimersByTime(300)
    trigger.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        pointerType: 'touch',
      }),
    )
    vi.advanceTimersByTime(200)
    trigger.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })

  const snapshot = () =>
    document.body.querySelector('.conversation-worktree-path-popup')
      ?.textContent ?? null
  expect(snapshot()).toBeNull()
})

it.each([
  { input: 'touch tap', pointerType: 'touch', isMobile: true },
  { input: 'PC mouse click', pointerType: 'mouse', isMobile: false },
])(
  'does not open the worktree path popup on a short $input',
  ({ pointerType, isMobile }) => {
    const trigger = renderWorktreePathBranch(
      '/workspace/sample/project/.worktrees/queue-recovery',
      isMobile,
    )

    act(() => {
      trigger.dispatchEvent(
        new PointerEvent('pointerdown', {
          bubbles: true,
          pointerType,
        }),
      )
      trigger.focus()
      trigger.dispatchEvent(
        new PointerEvent('pointerup', {
          bubbles: true,
          pointerType,
        }),
      )
      trigger.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    })

    const snapshot = () => ({
      focused: document.activeElement === trigger,
      popup: document.body.querySelector('.conversation-worktree-path-popup'),
    })
    expect(snapshot()).toEqual({ focused: true, popup: null })
  },
)

it('cancels the worktree path popup when touch moves before a long press', () => {
  vi.useFakeTimers()
  const trigger = renderWorktreePathBranch(
    '/workspace/sample/project/.worktrees/queue-recovery',
  )

  act(() => {
    trigger.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 1,
        pointerType: 'touch',
        clientX: 0,
        clientY: 0,
      }),
    )
    trigger.dispatchEvent(
      new PointerEvent('pointermove', {
        bubbles: true,
        pointerId: 1,
        pointerType: 'touch',
        clientX: 11,
        clientY: 0,
      }),
    )
    vi.advanceTimersByTime(500)
    trigger.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        pointerId: 1,
        pointerType: 'touch',
      }),
    )
  })

  const snapshot = () =>
    document.body.querySelector('.conversation-worktree-path-popup')
      ?.textContent ?? null
  expect(snapshot()).toBeNull()
})

it('prevents the context menu only for touch input', () => {
  const trigger = renderWorktreePathBranch(
    '/workspace/sample/project/.worktrees/queue-recovery',
  )
  const touchMenu = new MouseEvent('contextmenu', {
    bubbles: true,
    cancelable: true,
  })
  const mouseMenu = new MouseEvent('contextmenu', {
    bubbles: true,
    cancelable: true,
  })

  act(() => {
    trigger.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerType: 'touch',
      }),
    )
    trigger.dispatchEvent(touchMenu)
    trigger.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        pointerType: 'touch',
      }),
    )
    trigger.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerType: 'mouse',
        button: 2,
      }),
    )
    trigger.dispatchEvent(mouseMenu)
    trigger.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        pointerType: 'mouse',
        button: 2,
      }),
    )
  })

  const snapshot = () => ({
    touchPrevented: touchMenu.defaultPrevented,
    mousePrevented: mouseMenu.defaultPrevented,
  })
  expect(snapshot()).toEqual({ touchPrevented: true, mousePrevented: false })
})

it('does not render a worktree path popup when its path is null', () => {
  const trigger = renderWorktreePathBranch(null)

  const snapshot = () => ({
    triggerTabIndex: trigger.tabIndex,
    branchTitle: trigger.title,
    popup: document.body.querySelector('.conversation-worktree-path-popup'),
  })
  expect(snapshot()).toEqual({
    triggerTabIndex: -1,
    branchTitle: 'feature/queue-recovery',
    popup: null,
  })
})

it('opens the worktree path popup when its branch receives keyboard focus', async () => {
  const trigger = renderWorktreePathBranch(
    '/workspace/sample/project/.worktrees/queue-recovery',
  )
  const sentinel = document.createElement('button')
  sentinel.type = 'button'
  document.body.insertBefore(sentinel, container)
  for (const element of container.querySelectorAll<HTMLElement>(
    'button, a, input, select, textarea, [tabindex]',
  )) {
    if (element !== trigger) element.tabIndex = -1
  }
  try {
    sentinel.focus()
    await act(async () => userEvent.tab())

    const snapshot = () => ({
      tabIndex: trigger.tabIndex,
      focused: document.activeElement === trigger,
      focusVisible: trigger.matches(':focus-visible'),
      popupLines: Array.from(
        document.body.querySelector('.conversation-worktree-path-popup')
          ?.children ?? [],
        (line) => line.textContent,
      ),
    })
    expect(snapshot()).toEqual({
      tabIndex: 0,
      focused: true,
      focusVisible: true,
      popupLines: [
        'example/service · feature/queue-recovery',
        '/workspace/sample/project/.worktrees/queue-recovery',
      ],
    })
  } finally {
    sentinel.remove()
  }
})

it('shrinks task and branch labels while preserving task ID and session title', () => {
  container.style.width = '480px'
  const task = {
    id: 'example-open-task',
    number: 2048,
    title: 'Keep retry handling clear across every delivery path',
    priority: 1,
  }
  renderView(vi.fn().mockResolvedValue(true), {
    ...session,
    title: 'Review the retry flow',
    task,
    tasks: [task],
    repo: 'example/service',
    parent: {
      id: 'example-parent-session',
      title: 'Coordinate delivery across dependent services and workflows',
    },
    branch: 'feature/preserve-task-reference-before-branch-tail',
    worktreePath: '/workspace/example/service/.worktrees/retry-flow',
  })

  const taskId = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .session-task-link-id',
    ),
  )
  const taskTitle = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .session-task-title',
    ),
  )
  const branch = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .session-branch',
    ),
  )
  const taskLink = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .conversation-task-link',
    ),
  )
  const repositoryLine = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .conversation-repo-line',
    ),
  )
  const repositoryLink = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .conversation-repo-link',
    ),
  )
  const branchTrigger = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .conversation-worktree-path-trigger',
    ),
  )
  const repositoryOwner = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .session-repo-owner',
    ),
  )
  const repositoryName = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-context-line .session-repo-name',
    ),
  )
  const parentTitle = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-desktop-title > .conversation-parent > span:first-child',
    ),
  )
  const parentLink = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-desktop-title > .conversation-parent',
    ),
  )
  const sessionTitle = requireElement(
    container.querySelector<HTMLElement>(
      '.conversation-desktop-title .session-heading-title-row h1',
    ),
  )
  const sessionTitleHeading = requireElement(
    sessionTitle.closest<HTMLElement>('.session-title-heading'),
  )
  const context = requireElement(
    container.querySelector<HTMLElement>('.conversation-context-line'),
  )
  const snapshot = () => ({
    taskId: taskId.textContent,
    taskIdIsVisible: taskId.scrollWidth <= taskId.clientWidth,
    taskIdIsInsideContext: context.contains(taskId),
    taskTitleIsShortened: taskTitle.scrollWidth > taskTitle.clientWidth,
    branchTailIsShortened: branch.scrollWidth > branch.clientWidth,
    repositoryOwner: repositoryOwner.textContent,
    repositoryNameMinimumMatchesTextLimit:
      repositoryNameMinimumMatchesTextLimit(repositoryName),
    taskNameShrinksBeforeBranchTail:
      Number.parseFloat(window.getComputedStyle(taskLink).flexShrink) >
      Number.parseFloat(window.getComputedStyle(repositoryLine).flexShrink),
    branchTailShrinksBeforeRepository:
      Number.parseFloat(window.getComputedStyle(branchTrigger).flexShrink) >
      Number.parseFloat(window.getComputedStyle(repositoryLink).flexShrink),
    parentTitleIsShortened: parentTitle.scrollWidth > parentTitle.clientWidth,
    parentShrinksBeforeSessionTitle:
      Number.parseFloat(window.getComputedStyle(parentLink).flexShrink) >
      Number.parseFloat(
        window.getComputedStyle(sessionTitleHeading).flexShrink,
      ),
    sessionTitleIsShortened:
      sessionTitle.scrollWidth > sessionTitle.clientWidth,
  })
  expect(snapshot()).toEqual({
    taskId: 'P1 tq-2048',
    taskIdIsVisible: true,
    taskIdIsInsideContext: true,
    taskTitleIsShortened: true,
    branchTailIsShortened: true,
    repositoryOwner: 'example',
    repositoryNameMinimumMatchesTextLimit: true,
    taskNameShrinksBeforeBranchTail: true,
    branchTailShrinksBeforeRepository: true,
    parentTitleIsShortened: true,
    parentShrinksBeforeSessionTitle: true,
    sessionTitleIsShortened: false,
  })
})

it.each([
  { layout: 'desktop', isMobile: false },
  { layout: 'mobile', isMobile: true },
])(
  'does not show a conversation divider in the $layout pane',
  ({ isMobile }) => {
    renderView(
      vi.fn().mockResolvedValue(true),
      session,
      undefined,
      [],
      actions,
      isMobile,
    )

    const snapshot = () => ({
      visible: container.querySelector('.conversation-timeline') !== null,
    })
    expect(snapshot()).toEqual({ visible: false })
  },
)

it('opens the session info from the mobile title', () => {
  const onToggleSessionInfo = vi.fn<() => void>()
  renderView(
    vi.fn(() => Promise.resolve(true)),
    session,
    undefined,
    [],
    actions,
    true,
    [
      {
        id: 'sample-background-task',
        description: 'Inspect the retry flow',
        elapsedSeconds: 10,
        kind: 'subagent',
        agentType: 'Explorer',
      },
    ],
    [],
    false,
    onToggleSessionInfo,
  )
  const toggle = requireElement(
    container.querySelector<HTMLButtonElement>('.session-heading-info-button'),
  )

  act(() => {
    toggle.click()
  })

  const snapshot = () => ({
    expanded: toggle.getAttribute('aria-expanded'),
    popup: toggle.getAttribute('aria-haspopup'),
    text: toggle.textContent,
    calls: onToggleSessionInfo.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    expanded: 'false',
    popup: 'dialog',
    text: session.title,
    calls: 1,
  })
})

it('does not tell mobile review sessions to open crit on a Mac', () => {
  renderView(
    vi.fn(() => Promise.resolve(true)),
    { ...session, kind: 'Review' },
    undefined,
    [],
    actions,
    true,
  )

  const snapshot = () => ({
    mobileNotice: container.querySelector('.mobile-review-note')?.textContent,
  })
  expect(snapshot()).toEqual({ mobileNotice: undefined })
})

it('keeps the session info dots available without a waiting crit URL', () => {
  renderView(
    vi.fn(() => Promise.resolve(true)),
    {
      ...session,
      category: 'needs_action',
      kind: 'Review',
      critUrl: null,
    },
  )
  const missingUrl = container.querySelector('.session-info-dots') !== null

  renderView(
    vi.fn(() => Promise.resolve(true)),
    {
      ...session,
      category: 'done',
      kind: 'Review',
      critUrl: 'http://127.0.0.1:5000/review/sample',
    },
  )
  const notWaiting = container.querySelector('.session-info-dots') !== null

  const snapshot = () => ({ missingUrl, notWaiting })
  expect(snapshot()).toEqual({
    missingUrl: true,
    notWaiting: true,
  })
})

it('opens the crit session tab from the status band in one click', async () => {
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  function SessionInfoHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <ConversationPane
        session={{
          ...session,
          category: 'needs_action',
          activityStatus: 'stopped',
          isWaitingForCritReview: true,
          kind: 'Review',
          critUrl: 'https://crit.example.test/review/fixture',
          webUis: [],
        }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={() => {
          setSessionInfoOpen((open) => !open)
        }}
      />
    )
  }
  root = createRoot(container)
  act(() => root?.render(<SessionInfoHarness />))
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const reviewButton = await waitForState(
    () =>
      container.querySelector<HTMLButtonElement>(
        '.conversation-status-band-review',
      ) !== null,
  )
  if (!reviewButton) throw new Error('Expected the Crit review action')
  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '.conversation-status-band-review',
        ),
      ),
    )
  })
  const opened = await waitForState(
    () => container.querySelector('.web-ui-pane iframe') !== null,
  )

  const snapshot = () => ({
    opened,
    selectedTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    reviewUrl: container
      .querySelector<HTMLIFrameElement>('.web-ui-pane iframe')
      ?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({
    opened: true,
    selectedTab: 'crit',
    reviewUrl: 'https://crit.example.test/review/fixture',
  })
})

it('opens the draft session tab from the review band in one click', async () => {
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/review-documents')) {
      return Promise.resolve(
        jsonResponse([
          {
            id: 'fixture-review-document',
            kind: 'issue_comment',
            target: { issueNumber: 1234 },
            canSave: true,
            canFinish: true,
          },
        ]),
      )
    }
    if (url.endsWith('/review-documents/fixture-review-document')) {
      return Promise.resolve(
        jsonResponse({
          id: 'fixture-review-document',
          revision: 'fixture-revision',
          frontmatter: {},
          body: '',
        }),
      )
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  function SessionInfoHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <ConversationPane
        session={{
          ...session,
          kind: 'Review',
          reviewDocumentIds: ['fixture-review-document'],
          webUis: [],
        }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={() => {
          setSessionInfoOpen((open) => !open)
        }}
      />
    )
  }
  root = createRoot(container)
  act(() => root?.render(<SessionInfoHarness />))
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const reviewButton = await waitForState(
    () =>
      container.querySelector<HTMLButtonElement>(
        '.conversation-status-band-review',
      ) !== null,
  )
  if (!reviewButton) throw new Error('Expected the draft review action')
  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '.conversation-status-band-review',
        ),
      ),
    )
  })
  const reviewTab = await waitForState(
    () =>
      container.querySelector('[role="tab"][aria-selected="true"]')
        ?.textContent === 'Issue comment',
  )

  const snapshot = () => ({
    reviewTab,
    selectedTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    reviewAction: container.querySelector('.conversation-status-band-review')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    reviewTab: true,
    selectedTab: 'Issue comment',
    reviewAction: 'Open drafts →',
  })
})

it('keeps a review action result where it started after an epoch reset renumbers the messages', async () => {
  const firstMessage: ChatItem = {
    type: 'assistant',
    text: 'The draft is ready for review.',
    timestamp: '2000-01-01T00:00:00Z',
  }
  const existingToolSummary: ChatItem = {
    type: 'tool_summary',
    summary: 'Shell ×1',
    operations: [{ tool: 'exec', target: 'node fixture.js', failed: false }],
    timestamp: '2000-01-01T00:00:01Z',
  }
  const initialMessages: ChatItem[] = [
    firstMessage,
    existingToolSummary,
    {
      type: 'tool_in_progress',
      tool: 'exec',
      target: 'node fixture.js',
    },
  ]
  const messagesAfterToolCompletes: ChatItem[] = [
    firstMessage,
    {
      type: 'tool_summary',
      summary: 'Shell ×2',
      operations: [
        { tool: 'exec', target: 'node fixture.js', failed: false },
        { tool: 'exec', target: 'node fixture.js', failed: false },
      ],
      timestamp: '2000-01-01T00:00:01Z',
    },
  ]
  const laterMessage: ChatItem = {
    type: 'assistant',
    text: 'The issue check is complete.',
    timestamp: '2099-01-01T00:00:00Z',
  }
  let showLaterMessage = false
  let completeReviewAction: ((response: Response) => void) | undefined
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(
          showLaterMessage
            ? messagesResponse(
                [...messagesAfterToolCompletes, laterMessage],
                [],
                {
                  start: 0,
                  total: 3,
                  epoch: 'fixture-epoch-cobalt',
                  epochReset: true,
                },
              )
            : messagesResponse(initialMessages, [], {
                start: 40,
                total: 43,
                epoch: 'fixture-epoch-amber',
              }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/review-documents')) {
      return Promise.resolve(
        jsonResponse([
          {
            id: 'fixture-review-document',
            kind: 'issue_comment',
            target: { issueNumber: 51 },
            canSave: true,
            canFinish: true,
          },
        ]),
      )
    }
    if (url.endsWith('/review-documents/fixture-review-document')) {
      return Promise.resolve(
        jsonResponse({
          id: 'fixture-review-document',
          revision: 'fixture-revision',
          frontmatter: {},
          body: 'Fixture issue comment',
        }),
      )
    }
    if (url.endsWith('/review-document/action')) {
      return new Promise((resolve) => {
        completeReviewAction = resolve
      })
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function SessionInfoHarness() {
    const [refreshKey, setRefreshKey] = useState(0)
    return (
      <>
        <button
          type="button"
          onClick={() => {
            showLaterMessage = true
            setRefreshKey((current) => current + 1)
          }}
        >
          Refresh conversation
        </button>
        <ConversationPane
          session={{
            ...session,
            category: 'in_progress',
            kind: 'Review',
            reviewDocumentIds: ['fixture-review-document'],
            webUis: [],
          }}
          refreshKey={refreshKey}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
          sessionInfoOpen={false}
        />
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <SessionInfoHarness />
      </AsyncActionFeedbackProvider>,
    )
  })
  expect(
    await waitForState(() =>
      [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].some(
        (button) => button.textContent === 'Issue comment',
      ),
    ),
  ).toBe(true)
  await act(async () => {
    await userEvent.click(
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
          (button) => button.textContent === 'Issue comment',
        ) ?? null,
      ),
    )
  })
  expect(
    await waitForState(() =>
      [...container.querySelectorAll<HTMLButtonElement>('button')].some(
        (button) => button.textContent === 'Post comment',
      ),
    ),
  ).toBe(true)
  await act(async () => {
    await userEvent.click(
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('button')].find(
          (button) => button.textContent === 'Post comment',
        ) ?? null,
      ),
    )
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.async-action-item--line')?.textContent ===
        'Post comment in progress',
    ),
  ).toBe(true)

  await act(async () => {
    await userEvent.click(
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('button')].find(
          (button) => button.textContent === 'Refresh conversation',
        ) ?? null,
      ),
    )
  })
  expect(
    await waitForState(() =>
      [...container.querySelectorAll('.chat-assistant-message')].some(
        (message) => message.textContent === laterMessage.text,
      ),
    ),
  ).toBe(true)
  await act(async () => {
    completeReviewAction?.(
      jsonResponse({ success: true, revision: 'next-revision' }),
    )
    await Promise.resolve()
  })
  expect(
    await waitForState(
      () =>
        normalizeAsyncActionLineTime(
          container.querySelector('.async-action-item--line')?.textContent,
        ) === 'Post comment completed · <time>',
    ),
  ).toBe(true)

  const snapshot = () =>
    Array.from(
      container.querySelectorAll(
        '.conversation-scroll .chat-assistant-message, .conversation-scroll .chat-tool-summary, .conversation-scroll .async-action-item--line',
      ),
      (element) =>
        element.matches('.chat-tool-summary')
          ? 'tool summary'
          : normalizeAsyncActionLineTime(element.textContent),
    )
  expect(snapshot()).toEqual([
    'The draft is ready for review.',
    'tool summary',
    'Post comment completed · <time>',
    'The issue check is complete.',
  ])
})

it('exits Review after a draft load failure', async () => {
  const reviewDocuments = [
    {
      id: 'fixture-review-a',
      kind: 'issue_comment' as const,
      target: {
        repository: 'example/web-app',
        issueNumber: 412,
        title: 'Delivery checks fail on the fourth attempt',
      },
      canSave: true,
      canFinish: true,
    },
    {
      id: 'fixture-review-b',
      kind: 'pr_draft' as const,
      target: { repository: 'example/web-app', branch: 'feature/retry-limit' },
      canSave: true,
      canFinish: true,
    },
  ]
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/review-documents')) {
      return Promise.resolve(jsonResponse(reviewDocuments))
    }
    if (url.endsWith('/review-documents/fixture-review-a')) {
      return Promise.resolve(
        jsonResponse({
          id: 'fixture-review-a',
          revision: 'fixture-revision-a',
          frontmatter: { priority: 'normal' },
          body: 'Readable fixture draft',
        }),
      )
    }
    if (url.endsWith('/review-documents/fixture-review-b')) {
      return Promise.resolve(jsonResponse({}, 503))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function ReviewConversationHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <ConversationPane
        session={{
          ...session,
          kind: 'Review',
          reviewDocumentIds: ['fixture-review-a', 'fixture-review-b'],
          webUis: [],
        }}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={() => {
          setSessionInfoOpen((open) => !open)
        }}
        onCloseSessionInfo={() => {
          setSessionInfoOpen(false)
        }}
      />
    )
  }

  root = createRoot(container)
  act(() => root?.render(<ReviewConversationHarness />))
  const reviewActionReady = await waitForState(
    () =>
      container.querySelector<HTMLButtonElement>(
        '.conversation-status-band-review',
      ) !== null,
  )
  expect(reviewActionReady).toBe(true)
  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '.conversation-status-band-review',
        ),
      ),
    )
  })
  const reviewLoaded = await waitForState(
    () =>
      container.querySelector('.review-document-issue-comment-body')
        ?.textContent === 'Readable fixture draft',
  )
  expect(reviewLoaded).toBe(true)
  const nextDraft = requireElement(
    container.querySelector<HTMLButtonElement>('[aria-label="Next draft"]'),
  )
  await act(async () => userEvent.click(nextDraft))
  const draftErrorShown = await waitForState(
    () => container.querySelector('[role="alert"]') !== null,
  )
  expect(draftErrorShown).toBe(true)
  const failureSnapshot = () => ({
    alert: container.querySelector('[role="alert"]')?.textContent,
  })
  expect(failureSnapshot()).toEqual({
    alert: 'Could not load the draft: Request failed (503)Retry draft',
  })
  const conversationTab = requireElement(
    container.querySelector<HTMLButtonElement>(
      '#session-view-tab-conversation',
    ),
  )
  await act(async () => userEvent.click(conversationTab))
  const conversationSnapshot = () => ({
    selected: conversationTab.getAttribute('aria-selected'),
    draftPanelHidden: container
      .querySelector('#session-view-panel-review-document')
      ?.getAttribute('aria-hidden'),
  })
  const conversationRestored = await waitForState(() => {
    const state = conversationSnapshot()
    return state.selected === 'true' && state.draftPanelHidden === 'true'
  })
  expect(conversationRestored).toBe(true)
  expect(conversationSnapshot()).toEqual({
    selected: 'true',
    draftPanelHidden: 'true',
  })
})

it('directs Codex questions and permissions to the terminal', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  const codexActions: SessionActions = {
    message: true,
    answerQuestion: false,
    interrupt: true,
    openInTerminal: true,
    rewind: false,
  }
  renderView(
    onAction,
    { ...session, engine: 'codex' },
    undefined,
    [
      question,
      {
        type: 'permission',
        requestId: 'permission-request-codex',
        tool: 'Shell',
        description: 'Run the project formatter.',
      },
    ],
    codexActions,
  )
  let shortcutEvent: KeyboardEvent | null = null
  act(() => {
    shortcutEvent = dispatchKey(window, '1')
  })
  const terminalButtons = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.conversation-terminal-fallback button',
    ),
  )
  act(() => {
    terminalButtons.forEach((button) => {
      button.click()
    })
  })

  const snapshot = () => ({
    disabledChoices: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button',
      ),
      (button) => button.disabled,
    ),
    guidance: Array.from(
      container.querySelectorAll('.conversation-terminal-fallback span'),
      (element) => element.textContent,
    ),
    terminalButtons: terminalButtons.map((button) => ({
      label: button.getAttribute('aria-label'),
      title: button.title,
      text: button.textContent,
      hasIcon: button.querySelector('svg') !== null,
    })),
    composerDisabled: requireElement(
      container.querySelector<HTMLTextAreaElement>('textarea'),
    ).disabled,
    shortcutDefaultPrevented: shortcutEvent?.defaultPrevented,
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    disabledChoices: [true, true],
    guidance: [
      'Answer in terminal to continue.',
      'Review this permission in terminal.',
    ],
    terminalButtons: [
      {
        label: 'Open in terminal',
        title: 'Open in terminal',
        text: '',
        hasIcon: true,
      },
      {
        label: 'Open in terminal',
        title: 'Open in terminal',
        text: '',
        hasIcon: true,
      },
    ],
    composerDisabled: false,
    shortcutDefaultPrevented: false,
    actionCalls: [['focus'], ['focus']],
  })
})

it('keeps the message draft when sending fails', async () => {
  let completeSend: ((succeeded: boolean) => void) | undefined
  const onAction = vi.fn(
    () =>
      new Promise<boolean>((resolve) => {
        completeSend = resolve
      }),
  )
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Retain this draft')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  const draftWhileSending = textarea.value
  await act(async () => {
    completeSend?.(false)
    await Promise.resolve()
  })

  const snapshot = () => ({
    draftWhileSending,
    draft: textarea.value,
    storedDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
    actions: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    draftWhileSending: '',
    draft: 'Retain this draft',
    storedDraft: 'Retain this draft',
    actions: [['messages', { content: 'Retain this draft' }]],
  })
})

it('keeps text entered during a failed send', async () => {
  let completeSend: ((succeeded: boolean) => void) | undefined
  const onAction = vi.fn(
    () =>
      new Promise<boolean>((resolve) => {
        completeSend = resolve
      }),
  )
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Original request')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  setTextareaValue(textarea, 'New request')

  await act(async () => {
    completeSend?.(false)
    await Promise.resolve()
  })

  const snapshot = () => ({
    draft: textarea.value,
    storedDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
    actions: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    draft: 'New request',
    storedDraft: 'New request',
    actions: [['messages', { content: 'Original request' }]],
  })
})

it('does not restore a sent draft after the user clears a newer draft', async () => {
  let completeSend: ((succeeded: boolean) => void) | undefined
  const onAction = vi.fn(
    () =>
      new Promise<boolean>((resolve) => {
        completeSend = resolve
      }),
  )
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Original request')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  setTextareaValue(textarea, 'New request')
  setTextareaValue(textarea, '')

  await act(async () => {
    completeSend?.(false)
    await Promise.resolve()
  })

  const snapshot = () => ({
    draft: textarea.value,
    storedDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
    actions: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    draft: '',
    storedDraft: null,
    actions: [['messages', { content: 'Original request' }]],
  })
})

it('clears an IME composition restored after submitting from the send button', async () => {
  let completeSend: ((succeeded: boolean) => void) | undefined
  const onAction = vi.fn(
    () =>
      new Promise<boolean>((resolve) => {
        completeSend = resolve
      }),
  )
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const sentDraft = 'Composed request'
  setTextareaValue(textarea, sentDraft)
  act(() => {
    textarea.dispatchEvent(
      new CompositionEvent('compositionstart', { bubbles: true }),
    )
  })
  const sendButton = requireElement(
    container.querySelector<HTMLButtonElement>('[aria-label="Send message"]'),
  )

  act(() => {
    sendButton.click()
  })
  const draftWhileSending = textarea.value
  act(() => {
    setTextareaValue(textarea, 'Intermediate composition')
    textarea.dispatchEvent(
      new CompositionEvent('compositionend', {
        bubbles: true,
        data: sentDraft,
      }),
    )
    setTextareaValue(textarea, sentDraft)
  })
  await act(async () => {
    completeSend?.(true)
    await Promise.resolve()
  })

  const snapshot = () => ({
    draftWhileSending,
    draft: textarea.value,
    storedDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
    actions: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    draftWhileSending: '',
    draft: '',
    storedDraft: null,
    actions: [['messages', { content: sentDraft }]],
  })
})

it('opens the forked session with the selected message when storage rejects its draft', async () => {
  const originalSession = { ...session, engine: 'claude' as const }
  const forkedSession = { ...originalSession, id: 'fixture-fork-session' }
  const selectedSessions = vi.fn()
  const selectedMessage: ChatItem = {
    type: 'user',
    text: 'Revisit this request.',
    rewindId: 'fixture-user-message',
  }
  let completeRewind: ((response: Response) => void) | undefined
  const originalSetItem = Storage.prototype.setItem.bind(window.localStorage)
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation((key, value) => {
    if (key === `agent-watch-web:composer-draft:${forkedSession.id}`) {
      throw new Error('storage unavailable')
    }
    originalSetItem(key, value)
  })
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          url.includes(forkedSession.id)
            ? messagesResponse([])
            : messagesResponse([selectedMessage]),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse({ ...actions, rewind: true }))
    }
    if (url.endsWith('/rewind')) {
      return new Promise((resolve) => {
        completeRewind = resolve
      })
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function RewindHarness() {
    const [currentSession, setCurrentSession] = useState(originalSession)
    return (
      <ConversationPane
        key={currentSession.id}
        session={currentSession}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={(id) => {
          selectedSessions(id)
          setCurrentSession(forkedSession)
        }}
      />
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <RewindHarness />
      </AsyncActionFeedbackProvider>,
    )
  })
  expect(
    await waitForState(
      () => container.querySelector('.chat-rewind-menu summary') !== null,
    ),
  ).toBe(true)
  act(() => {
    container.querySelector<HTMLElement>('.chat-rewind-menu summary')?.click()
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.chat-rewind-menu button')
      ?.click()
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.async-action-toast-stack')?.textContent ===
        'Rewinding sessionChoose a retry policy',
    ),
  ).toBe(true)
  await act(async () => {
    completeRewind?.(jsonResponse({ sessionId: forkedSession.id }))
    await Promise.resolve()
  })
  expect(
    await waitForState(
      () =>
        container.querySelector<HTMLTextAreaElement>('textarea')?.value ===
        selectedMessage.text,
    ),
  ).toBe(true)

  const snapshot = () => ({
    selectedSessions: selectedSessions.mock.calls,
    rewindRequests: fetcher.mock.calls
      .filter(([, init]) => init?.method === 'POST')
      .map(([input, init]) => ({
        url: requestUrl(input),
        body:
          typeof init?.body === 'string'
            ? (JSON.parse(init.body) as unknown)
            : null,
      })),
    draft: window.localStorage.getItem(
      `agent-watch-web:composer-draft:${forkedSession.id}`,
    ),
    composer: container.querySelector<HTMLTextAreaElement>('textarea')?.value,
    feedback: container.querySelector('.async-action-toast-stack')?.textContent,
  })
  expect(snapshot()).toEqual({
    selectedSessions: [['fixture-fork-session']],
    rewindRequests: [
      {
        url: '/api/sessions/sample-session/rewind',
        body: {
          messageId: 'fixture-user-message',
          mode: 'conversation_and_code',
        },
      },
    ],
    draft: null,
    composer: 'Revisit this request.',
    feedback: 'Rewound sessionChoose a retry policy',
  })
})

it('shows rewind request errors without switching sessions or offering Retry', async () => {
  const originalSession = { ...session, engine: 'claude' as const }
  const forkedSession = { ...originalSession, id: 'fixture-fork-session' }
  const selectedSessions = vi.fn()
  const earlierMessage: ChatItem = {
    type: 'assistant',
    text: 'The request context is ready.',
    timestamp: '2000-01-01T00:00:00Z',
  }
  const selectedMessage: ChatItem = {
    type: 'user',
    text: 'Revisit this request.',
    rewindId: 'fixture-user-message',
    timestamp: '2000-01-01T00:00:01Z',
  }
  const laterMessage: ChatItem = {
    type: 'assistant',
    text: 'I will continue with the follow-up.',
    timestamp: '2000-01-01T00:00:02Z',
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([earlierMessage, selectedMessage, laterMessage]),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse({ ...actions, rewind: true }))
    }
    if (url.endsWith('/rewind')) {
      return Promise.resolve(
        jsonResponse({ error: 'The rewind could not be completed.' }, 500),
      )
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function RewindHarness() {
    const [currentSession, setCurrentSession] = useState(originalSession)
    return (
      <ConversationPane
        key={currentSession.id}
        session={currentSession}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={(id) => {
          selectedSessions(id)
          setCurrentSession(forkedSession)
        }}
      />
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <RewindHarness />
      </AsyncActionFeedbackProvider>,
    )
  })
  expect(
    await waitForState(
      () => container.querySelector('.chat-rewind-menu summary') !== null,
    ),
  ).toBe(true)
  act(() => {
    container.querySelector<HTMLElement>('.chat-rewind-menu summary')?.click()
  })
  await act(async () => {
    container
      .querySelector<HTMLButtonElement>('.chat-rewind-menu button')
      ?.click()
    await Promise.resolve()
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.async-action-toast-stack')?.textContent ===
        'Rewind failedChoose a retry policyThe rewind could not be completed.',
    ),
  ).toBe(true)

  const snapshot = () => ({
    selectedSessions: selectedSessions.mock.calls,
    rewindRequests: fetcher.mock.calls
      .filter(([, init]) => init?.method === 'POST')
      .map(([input, init]) => ({
        url: requestUrl(input),
        body:
          typeof init?.body === 'string'
            ? (JSON.parse(init.body) as unknown)
            : null,
      })),
    retryButtons: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.async-action-toast-stack .async-action-controls button',
      ),
      (button) => button.textContent,
    ),
    timelineOrder: Array.from(
      container.querySelectorAll(
        '.conversation-scroll .chat-assistant-message, .conversation-scroll .chat-user-group, .conversation-scroll .async-action-item--line',
      ),
      (element) =>
        element.matches('.async-action-item--line')
          ? 'rewind'
          : element.matches('.chat-user-group')
            ? 'selected request'
            : element.textContent,
    ),
    composer: container.querySelector<HTMLTextAreaElement>('textarea')?.value,
  })
  expect(snapshot()).toEqual({
    selectedSessions: [],
    rewindRequests: [
      {
        url: '/api/sessions/sample-session/rewind',
        body: {
          messageId: 'fixture-user-message',
          mode: 'conversation_and_code',
        },
      },
    ],
    retryButtons: [],
    timelineOrder: [
      'The request context is ready.',
      'rewind',
      'selected request',
      'I will continue with the follow-up.',
    ],
    composer: '',
  })
})

it('sends pasted file data with the message and keeps it when sending fails', async () => {
  const onAction = vi.fn(() => Promise.resolve(false))
  renderView(onAction, { ...session, id: crypto.randomUUID() })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const file = new File(['payload'], 'clipboard.bin', {
    type: 'application/octet-stream',
  })
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [file] },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.composer-attachment-name')?.textContent ===
        file.name,
    ),
  ).toBe(true)
  act(() => {
    void dispatchKey(textarea, 'Enter')
  })
  expect(await waitForState(() => onAction.mock.calls.length === 1)).toBe(true)

  const snapshot = () => ({
    actionCalls: onAction.mock.calls,
    attachmentNames: Array.from(
      container.querySelectorAll('.composer-attachment-name'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    actionCalls: [
      [
        'messages',
        {
          content: '',
          attachments: [
            {
              name: 'clipboard.bin',
              mimeType: 'application/octet-stream',
              size: 7,
              data: 'cGF5bG9hZA==',
            },
          ],
        },
      ],
    ],
    attachmentNames: ['clipboard.bin'],
  })
})

it('warns before leaving after its conversation pane unmounts', async () => {
  const sessionId = crypto.randomUUID()
  renderView(
    vi.fn(() => Promise.resolve(false)),
    {
      ...session,
      id: sessionId,
    },
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: {
      files: [
        new File(['payload'], 'fixture-attachment.bin', {
          type: 'application/octet-stream',
        }),
      ],
    },
  })
  act(() => {
    textarea.dispatchEvent(pasteEvent)
  })
  expect(
    await waitForState(
      () => container.querySelector('.composer-attachment') !== null,
    ),
  ).toBe(true)
  const event = new Event('beforeunload', { cancelable: true })

  act(() => {
    root?.unmount()
    root = null
    window.dispatchEvent(event)
  })

  expect(event.defaultPrevented).toBe(true)
})

it('warns before leaving while an attachment is being processed', async () => {
  let resolveOptimization: ((file: File) => void) | undefined
  optimizeImageAttachmentMock.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveOptimization = resolve
      }),
  )
  renderView(
    vi.fn(() => Promise.resolve(false)),
    {
      ...session,
      id: crypto.randomUUID(),
    },
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const file = new File(['payload'], 'fixture-pending.bin', {
    type: 'application/octet-stream',
  })
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [file] },
  })
  act(() => {
    textarea.dispatchEvent(pasteEvent)
  })
  await waitForState(() => resolveOptimization !== undefined)

  const duringProcessing = new Event('beforeunload', { cancelable: true })
  act(() => {
    window.dispatchEvent(duringProcessing)
  })
  await act(async () => {
    if (resolveOptimization === undefined) {
      throw new Error('Expected attachment optimization to start')
    }
    resolveOptimization(file)
    await Promise.resolve()
  })
  await waitForState(
    () => container.querySelector('.composer-attachment') !== null,
  )
  const whileQueued = new Event('beforeunload', { cancelable: true })
  act(() => {
    window.dispatchEvent(whileQueued)
  })

  const snapshot = () => ({
    duringProcessing: duringProcessing.defaultPrevented,
    whileQueued: whileQueued.defaultPrevented,
  })
  expect(snapshot()).toEqual({ duringProcessing: true, whileQueued: true })
})

it('attaches dropped files through the composer and sends their data', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, { ...session, id: crypto.randomUUID() })
  const file = new File(['payload'], 'dropped.png', { type: 'image/png' })
  const pane = requireElement(container.querySelector('.conversation-pane'))
  const dataTransfer = { types: ['Files'], files: [file], dropEffect: 'none' }
  const dragEnter = new Event('dragenter', { bubbles: true, cancelable: true })
  Object.defineProperty(dragEnter, 'dataTransfer', { value: dataTransfer })
  act(() => {
    pane.dispatchEvent(dragEnter)
  })
  const targetVisibleDuringDrag = container.querySelector(
    '.conversation-drop-target',
  )?.textContent
  const drop = new Event('drop', { bubbles: true, cancelable: true })
  Object.defineProperty(drop, 'dataTransfer', { value: dataTransfer })
  act(() => {
    pane.dispatchEvent(drop)
  })
  expect(
    await waitForState(
      () =>
        container
          .querySelector('.composer-attachment-image')
          ?.getAttribute('alt') === file.name,
    ),
  ).toBe(true)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  expect(
    await waitForState(
      () =>
        onAction.mock.calls.length === 1 &&
        container.querySelector('.composer-attachment') === null,
    ),
  ).toBe(true)

  const snapshot = () => ({
    targetVisibleDuringDrag,
    targetAfterDrop:
      container.querySelector('.conversation-drop-target')?.textContent ?? null,
    dropPrevented: drop.defaultPrevented,
    attachmentNames: Array.from(
      container.querySelectorAll('.composer-attachment-name'),
      (element) => element.textContent,
    ),
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    targetVisibleDuringDrag: 'Drop images to attach',
    targetAfterDrop: null,
    dropPrevented: true,
    attachmentNames: [],
    actionCalls: [
      [
        'messages',
        {
          content: '',
          attachments: [
            {
              name: 'dropped.png',
              mimeType: 'image/png',
              size: 7,
              data: 'cGF5bG9hZA==',
            },
          ],
        },
      ],
    ],
  })
})

it('attaches files dropped on a proposal comment without activating the conversation drop target', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, { ...session, id: crypto.randomUUID() }, undefined, [
    proposal,
  ])
  const file = new File(['payload'], 'dropped.png', { type: 'image/png' })
  const dataTransfer = { types: ['Files'], files: [file], dropEffect: 'none' }
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  const dispatchFileEvent = (
    type: 'dragenter' | 'dragleave' | 'dragover' | 'drop',
  ) => {
    const event = new Event(type, { bubbles: true, cancelable: true })
    Object.defineProperty(event, 'dataTransfer', { value: dataTransfer })
    act(() => {
      comment.dispatchEvent(event)
    })
    return event
  }

  const dragEnter = dispatchFileEvent('dragenter')
  const targetAfterDragEnter = container.querySelector(
    '.chat-proposal-card .file-drop-indicator',
  )
  const dragLeave = dispatchFileEvent('dragleave')
  const targetAfterDragLeave = container.querySelector(
    '.chat-proposal-card .file-drop-indicator',
  )
  dispatchFileEvent('dragenter')
  const dragOver = dispatchFileEvent('dragover')
  const targetAfterDragOver = container.querySelector(
    '.chat-proposal-card .file-drop-indicator',
  )
  const drop = dispatchFileEvent('drop')
  expect(
    await waitForState(
      () =>
        container.querySelector(
          '.chat-proposal-card .attachment-preview-item span',
        )?.textContent === file.name,
    ),
  ).toBe(true)

  const snapshot = () => ({
    dragEnterPrevented: dragEnter.defaultPrevented,
    dragLeavePrevented: dragLeave.defaultPrevented,
    dragOverPrevented: dragOver.defaultPrevented,
    dropPrevented: drop.defaultPrevented,
    targetAfterDragEnter: targetAfterDragEnter?.textContent ?? null,
    targetAfterDragLeave: targetAfterDragLeave?.textContent ?? null,
    targetAfterDragOver: targetAfterDragOver?.textContent ?? null,
    targetAfterDrop:
      container.querySelector('.conversation-drop-target')?.textContent ?? null,
    commentAttachmentNames: Array.from(
      container.querySelectorAll(
        '.chat-proposal-card .attachment-preview-item span',
      ),
      (element) => element.textContent,
    ),
    composerAttachmentCount: container.querySelectorAll(
      '.conversation-composer .composer-attachment',
    ).length,
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    dragEnterPrevented: true,
    dragLeavePrevented: false,
    dragOverPrevented: true,
    dropPrevented: true,
    targetAfterDragEnter: 'Drop files to attach',
    targetAfterDragLeave: null,
    targetAfterDragOver: 'Drop files to attach',
    targetAfterDrop: null,
    commentAttachmentNames: ['dropped.png'],
    composerAttachmentCount: 0,
    actionCalls: [],
  })
})

it('hides the drop target when a file drag leaves the conversation', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction)
  const pane = requireElement(container.querySelector('.conversation-pane'))
  const dataTransfer = { types: ['Files'], files: [] }
  const dragEnter = new Event('dragenter', { bubbles: true, cancelable: true })
  Object.defineProperty(dragEnter, 'dataTransfer', { value: dataTransfer })
  act(() => {
    pane.dispatchEvent(dragEnter)
  })
  const targetAfterEnter = container.querySelector(
    '.conversation-drop-target',
  )?.textContent
  const dragLeave = new Event('dragleave', { bubbles: true, cancelable: true })
  Object.defineProperty(dragLeave, 'dataTransfer', { value: dataTransfer })
  act(() => {
    pane.dispatchEvent(dragLeave)
  })

  const snapshot = () => ({
    targetAfterEnter,
    targetAfterLeave:
      container.querySelector('.conversation-drop-target')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    targetAfterEnter: 'Drop images to attach',
    targetAfterLeave: null,
  })
})

it('clears pasted attachments after a successful send', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, { ...session, id: crypto.randomUUID() })
  const file = new File(['payload'], 'clipboard.bin', {
    type: 'application/octet-stream',
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [file] },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.composer-attachment-name')?.textContent ===
        file.name,
    ),
  ).toBe(true)
  act(() => {
    void dispatchKey(textarea, 'Enter')
  })
  expect(
    await waitForState(
      () =>
        onAction.mock.calls.length === 1 &&
        container.querySelector('.composer-attachment') === null,
    ),
  ).toBe(true)

  const snapshot = () => ({
    actionCalls: onAction.mock.calls,
    attachmentNames: Array.from(
      container.querySelectorAll('.composer-attachment-name'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    actionCalls: [
      [
        'messages',
        {
          content: '',
          attachments: [
            {
              name: 'clipboard.bin',
              mimeType: 'application/octet-stream',
              size: 7,
              data: 'cGF5bG9hZA==',
            },
          ],
        },
      ],
    ],
    attachmentNames: [],
  })
})

it('names the attachment that crosses the message size limit before sending', async () => {
  const onAction = vi.fn(() => Promise.resolve(false))
  renderView(onAction, { ...session, id: crypto.randomUUID() })
  const firstFile = new File(['first'], 'first.bin', {
    type: 'application/octet-stream',
  })
  const limitCrossingFile = new File(['second'], 'limit-crossing.bin', {
    type: 'application/octet-stream',
  })
  Object.defineProperty(firstFile, 'size', {
    value: 30 * 1024 * 1024,
  })
  Object.defineProperty(limitCrossingFile, 'size', {
    value: 21 * 1024 * 1024,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [firstFile, limitCrossingFile] },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  expect(
    await waitForState(
      () => container.querySelectorAll('.composer-attachment').length === 2,
    ),
  ).toBe(true)
  act(() => {
    void dispatchKey(textarea, 'Enter')
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('[role="alert"]')?.textContent ===
        'limit-crossing.bin would exceed the 50 MiB attachment limit',
    ),
  ).toBe(true)

  const snapshot = () => ({
    error: container.querySelector('[role="alert"]')?.textContent ?? null,
    attachmentNames: Array.from(
      container.querySelectorAll('.composer-attachment-name'),
      (element) => element.textContent,
    ),
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    error: 'limit-crossing.bin would exceed the 50 MiB attachment limit',
    attachmentNames: ['first.bin', 'limit-crossing.bin'],
    actionCalls: [],
  })
})

it('names and blocks the attachment that crosses the attachment count limit', async () => {
  const onAction = vi.fn(() => Promise.resolve(false))
  renderView(onAction, { ...session, id: crypto.randomUUID() })
  const files = Array.from(
    { length: 17 },
    (_, index) => new File(['x'], `file-${String(index + 1)}.txt`),
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  expect(
    await waitForState(
      () =>
        container.querySelectorAll('.composer-attachment').length ===
        files.length,
    ),
  ).toBe(true)
  act(() => {
    void dispatchKey(textarea, 'Enter')
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('[role="alert"]')?.textContent ===
        'file-17.txt exceeds the limit of 16 attachments per message',
    ),
  ).toBe(true)

  const snapshot = () => ({
    error: container.querySelector('[role="alert"]')?.textContent ?? null,
    attachmentNames: Array.from(
      container.querySelectorAll('.composer-attachment-name'),
      (element) => element.textContent,
    ),
    actionCalls: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    error: 'file-17.txt exceeds the limit of 16 attachments per message',
    attachmentNames: [
      'file-1.txt',
      'file-2.txt',
      'file-3.txt',
      'file-4.txt',
      'file-5.txt',
      'file-6.txt',
      'file-7.txt',
      'file-8.txt',
      'file-9.txt',
      'file-10.txt',
      'file-11.txt',
      'file-12.txt',
      'file-13.txt',
      'file-14.txt',
      'file-15.txt',
      'file-16.txt',
      'file-17.txt',
    ],
    actionCalls: [],
  })
})

it('shows a server attachment validation error and retains the rejected attachment', async () => {
  const currentSession = { ...session, id: crypto.randomUUID() }
  const jsonResponse = (body: unknown, status = 200) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    if (requestUrl(input).endsWith('/actions')) {
      return Promise.resolve(
        jsonResponse({
          message: true,
          answerQuestion: false,
          interrupt: false,
          openInTerminal: true,
          rewind: false,
        }),
      )
    }
    if (init?.method === 'POST') {
      return Promise.resolve(
        jsonResponse({ error: 'file attachment data is invalid' }, 400),
      )
    }
    return Promise.resolve(jsonResponse(messagesResponse([])))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={currentSession}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  expect(
    await waitForState(
      () =>
        container
          .querySelector('.conversation-composer')
          ?.getAttribute('data-actions-settled') === 'true',
    ),
  ).toBe(true)

  const file = new File(['not an image'], 'document.pdf', {
    type: 'application/pdf',
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [file] },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('.composer-attachment-name')?.textContent ===
        file.name,
    ),
  ).toBe(true)
  act(() => {
    void dispatchKey(textarea, 'Enter')
  })
  expect(
    await waitForState(
      () =>
        container.querySelector('[role="alert"]')?.textContent ===
          'file attachment data is invalid' &&
        fetcher.mock.calls.length === 3 &&
        container.querySelector('.composer-attachment-name')?.textContent ===
          file.name,
    ),
  ).toBe(true)

  const snapshot = () => ({
    error: container.querySelector('[role="alert"]')?.textContent ?? null,
    attachmentName: container.querySelector('.composer-attachment-name')
      ?.textContent,
    postBody: normalizeQueuedMessagePostBody(fetcher.mock.calls[2]?.[1]?.body),
  })
  expect(snapshot()).toEqual({
    error: 'file attachment data is invalid',
    attachmentName: 'document.pdf',
    postBody: JSON.stringify({
      content: '',
      messageId: '<message-id>',
      attachments: [
        {
          name: 'document.pdf',
          mimeType: 'application/pdf',
          size: 12,
          data: 'bm90IGFuIGltYWdl',
        },
      ],
    }),
  })
})

it('waits for pasted image optimization and sends the optimized attachment', async () => {
  const currentSession = { ...session, id: crypto.randomUUID() }
  const fetcher = vi.fn<typeof fetch>((input) =>
    Promise.resolve(
      requestUrl(input).endsWith('/actions')
        ? jsonResponse({
            message: true,
            answerQuestion: false,
            interrupt: false,
            openInTerminal: true,
            rewind: false,
          })
        : jsonResponse(messagesResponse([])),
    ),
  )
  vi.stubGlobal('fetch', fetcher)
  const optimizedFile = new File(['optimized'], 'photo.jpg', {
    type: 'image/jpeg',
  })
  let finishOptimization: ((file: File) => void) | undefined
  optimizeImageAttachmentMock.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finishOptimization = resolve
      }),
  )
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={currentSession}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  expect(
    await waitForState(
      () =>
        container.querySelector<HTMLTextAreaElement>('textarea')?.disabled ===
        false,
    ),
  ).toBe(true)

  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Inspect this photo.')
  const file = new File(['source'], 'photo.heic', { type: 'image/heic' })
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [file] },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  expect(
    await waitForState(
      () => optimizeImageAttachmentMock.mock.calls.length === 1,
    ),
  ).toBe(true)

  const sendButton = requireElement(
    container.querySelector<HTMLButtonElement>('[aria-label="Send message"]'),
  )
  expect(sendButton.disabled).toBe(true)
  const form = requireElement(sendButton.closest('form'))
  act(() => {
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  })
  expect(fetcher.mock.calls[2]).toBeUndefined()

  const complete = finishOptimization
  if (complete === undefined) throw new Error('Expected optimization to start')
  await act(async () => {
    complete(optimizedFile)
    await Promise.resolve()
  })
  expect(
    await waitForState(
      () =>
        container
          .querySelector('.composer-attachment-image')
          ?.getAttribute('alt') === 'photo.jpg' && !sendButton.disabled,
    ),
  ).toBe(true)
  act(() => {
    sendButton.click()
  })
  expect(
    await waitForState(() => fetcher.mock.calls[2]?.[1]?.body !== undefined),
  ).toBe(true)

  const sentBody = () => fetcher.mock.calls[2]?.[1]?.body
  expect(normalizeQueuedMessagePostBody(sentBody())).toEqual(
    JSON.stringify({
      content: 'Inspect this photo.',
      messageId: '<message-id>',
      attachments: [
        {
          name: 'photo.jpg',
          mimeType: 'image/jpeg',
          size: 9,
          data: 'b3B0aW1pemVk',
        },
      ],
    }),
  )
})

it('clears the message draft after a successful send', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Send this message')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  await act(async () => {
    await Promise.resolve()
  })

  const snapshot = () => ({
    draft: textarea.value,
    storedDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
    actions: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    draft: '',
    storedDraft: null,
    actions: [['messages', { content: 'Send this message' }]],
  })
})

it('sends a message while session actions are still loading', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [], null)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const sendButton = requireElement(
    container.querySelector<HTMLButtonElement>('[aria-label="Send message"]'),
  )
  const beforeTyping = {
    composerDisabled: textarea.disabled,
    sendDisabled: sendButton.disabled,
  }
  setTextareaValue(textarea, 'Send while actions load')
  const beforeSending = {
    composerDisabled: textarea.disabled,
    sendDisabled: sendButton.disabled,
  }
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  await act(async () => {
    await Promise.resolve()
  })

  const snapshot = () => ({
    beforeTyping,
    beforeSending,
    afterSending: {
      draft: textarea.value,
      actionCalls: onAction.mock.calls,
    },
  })
  expect(snapshot()).toEqual({
    beforeTyping: { composerDisabled: false, sendDisabled: true },
    beforeSending: { composerDisabled: false, sendDisabled: false },
    afterSending: {
      draft: '',
      actionCalls: [['messages', { content: 'Send while actions load' }]],
    },
  })
})

it('keeps text added after a send starts', async () => {
  let completeSend: ((succeeded: boolean) => void) | undefined
  const onAction = vi.fn(
    () =>
      new Promise<boolean>((resolve) => {
        completeSend = resolve
      }),
  )
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'First message')
  act(() => {
    dispatchKey(textarea, 'Enter')
  })
  setTextareaValue(textarea, 'Next message')

  await act(async () => {
    completeSend?.(true)
    await Promise.resolve()
  })

  const snapshot = () => ({
    draft: textarea.value,
    storedDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
    actions: onAction.mock.calls,
  })
  expect(snapshot()).toEqual({
    draft: 'Next message',
    storedDraft: 'Next message',
    actions: [['messages', { content: 'First message' }]],
  })
})

it('restores the message draft after the conversation is remounted', () => {
  renderView(() => Promise.resolve(true))
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Continue this draft')

  act(() => {
    root?.unmount()
  })
  root = null
  renderView(() => Promise.resolve(true))

  const snapshot = () => ({
    draft: container.querySelector<HTMLTextAreaElement>('textarea')?.value,
    storedDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
  })
  expect(snapshot()).toEqual({
    draft: 'Continue this draft',
    storedDraft: 'Continue this draft',
  })
})

it('keeps the composer usable when browser storage is unavailable', () => {
  vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
    throw new Error('storage unavailable')
  })
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('storage unavailable')
  })
  renderView(() => Promise.resolve(true))
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Keep editing in memory')
  const beforeUnload = new Event('beforeunload', { cancelable: true })
  act(() => {
    window.dispatchEvent(beforeUnload)
  })

  const snapshot = () => ({
    draft: textarea.value,
    composerVisible: textarea.isConnected,
    unloadPrevented: beforeUnload.defaultPrevented,
    storageNotice: container.querySelector('.conversation-error[role="status"]')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    draft: 'Keep editing in memory',
    composerVisible: true,
    unloadPrevented: true,
    storageNotice:
      'Browser storage is unavailable. Drafts may not survive a page reload.',
  })
})

it('reports when a draft cannot be saved after loading storage succeeds', () => {
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('storage unavailable')
  })
  renderView(() => Promise.resolve(true))
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Keep editing in memory')

  const snapshot = () => ({
    draft: textarea.value,
    composerVisible: textarea.isConnected,
    storageNotice: container.querySelector('.conversation-error[role="status"]')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    draft: 'Keep editing in memory',
    composerVisible: true,
    storageNotice:
      'Browser storage is unavailable. Drafts may not survive a page reload.',
  })
})

it('keeps drafts separate for each session', () => {
  renderView(() => Promise.resolve(true))
  setTextareaValue(
    requireElement(container.querySelector<HTMLTextAreaElement>('textarea')),
    'First session draft',
  )

  act(() => {
    root?.unmount()
  })
  root = null
  renderView(() => Promise.resolve(true), { ...session, id: 'another-session' })
  const otherTextarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(otherTextarea, 'Second session draft')

  act(() => {
    root?.unmount()
  })
  root = null
  renderView(() => Promise.resolve(true))

  const snapshot = () => ({
    selectedDraft:
      container.querySelector<HTMLTextAreaElement>('textarea')?.value,
    firstSessionDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:sample-session',
    ),
    secondSessionDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:another-session',
    ),
  })
  expect(snapshot()).toEqual({
    selectedDraft: 'First session draft',
    firstSessionDraft: 'First session draft',
    secondSessionDraft: 'Second session draft',
  })
})

it('blocks duplicate sends and shows their pending status', async () => {
  let completeSend: ((succeeded: boolean) => void) | undefined
  const onAction = vi.fn(
    () =>
      new Promise<boolean>((resolve) => {
        completeSend = resolve
      }),
  )
  renderView(onAction)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Send once')
  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(textarea, 'Enter'))
    events.push(dispatchKey(textarea, 'Enter'))
  })
  const sendButton = requireElement(
    container.querySelector<HTMLButtonElement>('[aria-label="Send message"]'),
  )
  const duringSend = () => ({
    actionCalls: onAction.mock.calls,
    buttonDisabled: sendButton.disabled,
    defaultPrevented: events.map((event) => event.defaultPrevented),
    draft: textarea.value,
    status: container.querySelector('.composer-status')?.textContent ?? null,
  })
  const pendingSnapshot = duringSend()

  await act(async () => {
    completeSend?.(true)
    await Promise.resolve()
  })

  const snapshot = () => ({
    duringSend: pendingSnapshot,
    afterSend: {
      buttonDisabled: sendButton.disabled,
      draft: textarea.value,
      status: container.querySelector('.composer-status')?.textContent ?? null,
    },
  })
  const expected = {
    duringSend: {
      actionCalls: [['messages', { content: 'Send once' }]],
      buttonDisabled: true,
      defaultPrevented: [true, true],
      draft: '',
      status: 'Sending…',
    },
    afterSend: {
      buttonDisabled: true,
      draft: '',
      status: null,
    },
  }
  expect(snapshot()).toEqual(expected)
})

it('follows new messages at the bottom without moving a reader who scrolled up', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  const firstMessage: ChatItem = {
    type: 'assistant',
    text: 'First message',
  }
  renderView(onAction, session, undefined, [firstMessage])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [firstMessage])
  scrollToPosition(scroll, 200)
  const initialBottom = scroll.scrollTop

  act(() => {
    scroll.dispatchEvent(new Event('wheel'))
  })
  setHeight(500)
  renderView(onAction, session, undefined, [
    firstMessage,
    { type: 'assistant', text: 'Second message' },
  ])
  const afterNewMessage = scroll.scrollTop

  act(() => {
    scroll.scrollTop = 40
    scroll.dispatchEvent(new Event('scroll'))
  })
  setHeight(600)
  renderView(onAction, session, undefined, [
    firstMessage,
    { type: 'assistant', text: 'Second message' },
    { type: 'assistant', text: 'Third message' },
  ])
  const whileReadingEarlierMessages = scroll.scrollTop

  act(() => {
    scroll.scrollTop = 500
    scroll.dispatchEvent(new Event('scroll'))
  })
  setHeight(700)
  renderView(onAction, session, undefined, [
    firstMessage,
    { type: 'assistant', text: 'Second message' },
    { type: 'assistant', text: 'Third message' },
    { type: 'assistant', text: 'Fourth message' },
  ])

  const snapshot = () => ({
    initialBottom,
    afterNewMessage,
    whileReadingEarlierMessages,
    afterReturningToBottom: scroll.scrollTop,
  })
  expect(snapshot()).toEqual({
    initialBottom: 200,
    afterNewMessage: 400,
    whileReadingEarlierMessages: 40,
    afterReturningToBottom: 600,
  })
})

it('follows linked-window updates and resumes after returning to latest', () => {
  const anchorMessage: ChatItem = {
    type: 'assistant',
    id: 'fixture-window-anchor',
    text: 'Linked context.',
  }
  const latestMessages: ChatItem[] = [
    {
      type: 'assistant',
      id: 'fixture-window-latest-1',
      text: 'The latest response.',
    },
  ]
  const onBackToLatest = vi.fn()
  renderLinkedWindowView([anchorMessage], latestMessages, onBackToLatest)
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderLinkedWindowView([anchorMessage], latestMessages, onBackToLatest)
  scrollToPosition(scroll, 200)

  setHeight(400)
  const afterPoll = [
    ...latestMessages,
    {
      type: 'assistant' as const,
      id: 'fixture-window-latest-2',
      text: 'A new response arrived.',
    },
  ]
  renderLinkedWindowView([anchorMessage], afterPoll, onBackToLatest)
  const followedPoll = scroll.scrollTop

  scrollToPosition(scroll, 40)
  setHeight(500)
  renderLinkedWindowView(
    [anchorMessage],
    [
      ...afterPoll,
      {
        type: 'assistant',
        id: 'fixture-window-latest-3',
        text: 'Another response arrived.',
      },
    ],
    onBackToLatest,
  )
  const preservedReadingPosition = scroll.scrollTop
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.conversation-back-to-latest',
      ),
    ).click()
  })
  const returnedToLatest = scroll.scrollTop

  setHeight(600)
  renderLinkedWindowView(
    [anchorMessage],
    [
      ...afterPoll,
      {
        type: 'assistant',
        id: 'fixture-window-latest-3',
        text: 'Another response arrived.',
      },
      {
        type: 'assistant',
        id: 'fixture-window-latest-4',
        text: 'The next response arrived.',
      },
    ],
    onBackToLatest,
  )

  const snapshot = () => ({
    followedPoll,
    preservedReadingPosition,
    returnedToLatest,
    followsAfterReturning: scroll.scrollTop,
    backCalls: onBackToLatest.mock.calls,
  })
  expect(snapshot()).toEqual({
    followedPoll: 300,
    preservedReadingPosition: 40,
    returnedToLatest: 400,
    followsAfterReturning: 500,
    backCalls: [[]],
  })
})

it('keeps the answered proposal in place as the conversation continues', () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  const firstMessage: ChatItem = {
    type: 'assistant',
    text: 'Earlier message',
  }
  const latestMessage: ChatItem = {
    type: 'assistant',
    text: 'Latest message',
  }
  const pendingProposal: ChatItem = {
    type: 'proposal',
    seq: 1,
    title: 'Choose a response',
    summary: null,
    options: [
      {
        label: 'Option A',
        description: null,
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
  const resolvedProposal: ChatItem = {
    ...pendingProposal,
    answer: { choice: 0, comment: null },
    resolved: true,
  }
  renderView(onAction, session, undefined, [
    firstMessage,
    latestMessage,
    pendingProposal,
  ])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [
    firstMessage,
    latestMessage,
    pendingProposal,
  ])
  scrollToPosition(scroll, 100)
  const proposalRow = requireElement(
    scroll.querySelector<HTMLElement>('.chat-proposal-card'),
  )

  setHeight(500)
  renderView(onAction, session, undefined, [
    firstMessage,
    latestMessage,
    resolvedProposal,
    { type: 'assistant', text: 'The answer is being used' },
  ])

  const snapshot = () => ({
    scrollTop: scroll.scrollTop,
    proposalPosition: Array.from(scroll.children).indexOf(proposalRow),
    proposalPreserved:
      scroll.querySelector('.chat-proposal-card') === proposalRow,
  })
  expect(snapshot()).toEqual({
    scrollTop: 100,
    proposalPosition: 3,
    proposalPreserved: true,
  })
})

it('follows the bottom when an uncached conversation with a pending card loads', async () => {
  const pendingProposal: ChatItem = {
    ...proposal,
    seq: 64,
    title: 'Choose a recovery strategy',
    summary: 'Review the available recovery steps.',
  }
  const firstPageMessages: ChatItem[] = [
    ...Array.from({ length: 12 }, () => ({
      type: 'assistant' as const,
      text: 'Earlier history fills the conversation. '.repeat(10),
    })),
    pendingProposal,
  ]
  let resolveMessages: ((response: Response) => void) | undefined
  const firstPageResponse = new Promise<Response>((resolve) => {
    resolveMessages = resolve
  })
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return firstPageResponse
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(() => resolveMessages !== undefined)
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 100, 100)
  setHeight(500)

  await act(async () => {
    resolveMessages?.(
      jsonResponse(
        messagesResponse(firstPageMessages, [], {
          start: 0,
          total: firstPageMessages.length,
          epoch: 'fixture-epoch-amber',
        }),
      ),
    )
    await firstPageResponse
  })
  await waitForState(
    () => container.querySelector('.chat-proposal-card') !== null,
  )

  const snapshot = () => ({ scrollTop: scroll.scrollTop })
  expect(snapshot()).toEqual({ scrollTop: 400 })
})

it('keeps a full-height resolved todo at the bottom without spacer padding', () => {
  const earlierContext: ChatItem = {
    type: 'assistant',
    text: 'Earlier timeline context. '.repeat(40),
  }
  const pendingTodo: ChatItem = {
    type: 'todo',
    seq: 64,
    title: 'Review the recovery plan',
    detail: 'Review the recovery steps before proceeding. '.repeat(40),
    completed: false,
    resolution: null,
    comment: null,
  }
  const messages = [earlierContext, pendingTodo]
  renderConversationMessages(messages, 5)
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  scroll.style.height = '360px'
  scroll.style.flex = 'none'
  renderConversationMessages(messages.slice(), 5)
  act(() => {
    requireElement(
      scroll.querySelector<HTMLButtonElement>('.collapsible-text__toggle'),
    ).click()
  })
  scrollToPosition(scroll, scroll.scrollHeight - scroll.clientHeight)
  const pendingCardRect = requireElement(
    scroll.querySelector<HTMLElement>('.chat-todo-card'),
  ).getBoundingClientRect()
  const earlierContextVisible = (() => {
    const rect = requireElement(
      scroll.querySelector<HTMLElement>('.chat-assistant-message'),
    ).getBoundingClientRect()
    const bounds = scroll.getBoundingClientRect()
    return rect.top < bounds.bottom && rect.bottom > bounds.top
  })()
  const initialState = {
    todoFillsViewport: pendingCardRect.height >= scroll.clientHeight,
    todoVisible:
      pendingCardRect.top < scroll.getBoundingClientRect().bottom &&
      pendingCardRect.bottom > scroll.getBoundingClientRect().top,
    earlierContextVisible,
    atBottom:
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight <= 24,
  }

  const resolvedTodo: ChatItem = {
    ...pendingTodo,
    completed: true,
    resolution: 'completed',
  }
  renderConversationMessages([earlierContext, resolvedTodo], 5)

  const card = requireElement(
    scroll.querySelector<HTMLElement>('.chat-todo-card'),
  )
  const bounds = scroll.getBoundingClientRect()
  const paddingBottom = Number.parseFloat(
    window.getComputedStyle(scroll).paddingBottom,
  )
  const rowGap = Number.parseFloat(window.getComputedStyle(scroll).rowGap)
  const snapshot = () => ({
    cardVisible:
      card.getBoundingClientRect().top < bounds.bottom &&
      card.getBoundingClientRect().bottom > bounds.top,
    blankSpaceAfterCard: Math.round(
      bounds.bottom -
        paddingBottom -
        rowGap -
        card.getBoundingClientRect().bottom,
    ),
    hasExtraPadding:
      scroll.style.getPropertyValue(
        '--conversation-anchor-extra-padding-bottom',
      ) !== '',
  })
  const result = () => ({ initialState, afterResolution: snapshot() })
  const expected = {
    initialState: {
      todoFillsViewport: true,
      todoVisible: true,
      earlierContextVisible: false,
      atBottom: true,
    },
    afterResolution: {
      cardVisible: true,
      blankSpaceAfterCard: 0,
      hasExtraPadding: false,
    },
  }
  expect(result()).toEqual(expected)
})

it('preserves visible rows when clearing compensation above the scroll limit', () => {
  const scroll = document.createElement('div')
  scroll.style.cssText =
    'display: flex; flex-direction: column; height: 200px; width: 400px; overflow-y: auto'
  const children = Array.from({ length: 10 }, (_, index) => {
    const child = document.createElement('div')
    child.style.cssText =
      'box-sizing: border-box; flex: 0 0 100px; height: 100px'
    child.textContent = `Timeline row ${String(index)}`
    scroll.append(child)
    return child
  })
  const compensatedChild = children[1]
  if (compensatedChild === undefined) throw new Error('Expected a timeline row')
  compensatedChild.style.marginBlockStart = '120px'
  const anchorOffsets = new Map<HTMLElement, ConversationAnchorSpacing>([
    [
      compensatedChild,
      {
        offset: 120,
        baseMarginBlockStart: 0,
        originalMarginBlockStart: '',
      },
    ],
  ])
  container.append(scroll)

  scroll.scrollTop = scroll.scrollHeight - scroll.clientHeight - 30
  const bounds = scroll.getBoundingClientRect()
  const visibleBefore = children.flatMap((child) => {
    const rect = child.getBoundingClientRect()
    return rect.top < bounds.bottom && rect.bottom > bounds.top
      ? [{ element: child, top: rect.top }]
      : []
  })
  const compensationOffscreenBefore =
    compensatedChild.getBoundingClientRect().bottom <= bounds.top
  const distanceFromScrollLimit =
    scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight
  clearOffscreenConversationScrollCompensation(
    scroll,
    readConversationChildLayout(scroll),
    anchorOffsets,
    0,
    new Set(),
    false,
    (element, scrollTop) => {
      element.scrollTop = scrollTop
    },
  )
  const visibleAfter = new Map(
    children.flatMap((child) => {
      const rect = child.getBoundingClientRect()
      return rect.top < bounds.bottom && rect.bottom > bounds.top
        ? [[child, rect.top] as const]
        : []
    }),
  )

  const actual = () => ({
    compensationOffscreenBefore,
    distanceFromScrollLimit,
    compensationCleared:
      compensatedChild.style.marginBlockStart === '' &&
      anchorOffsets.size === 0,
    visibleRowsBefore: visibleBefore.map(({ element }) =>
      children.indexOf(element),
    ),
    visibleRowsStillVisible: visibleBefore.map(({ element }) =>
      visibleAfter.has(element),
    ),
    visibleRowTopDeltas: visibleBefore.map(({ element, top }) =>
      Math.round((visibleAfter.get(element) ?? top) - top),
    ),
  })
  const expected = {
    compensationOffscreenBefore: true,
    distanceFromScrollLimit: 30,
    compensationCleared: true,
    visibleRowsBefore: [7, 8, 9],
    visibleRowsStillVisible: [true, true, true],
    visibleRowTopDeltas: [0, 0, 0],
  }
  expect(actual()).toEqual(expected)
})

it('keeps following when a hidden active tool becomes visible', () => {
  const hiddenTool: ChatItem = {
    type: 'tool_in_progress',
    tool: 'exec',
    target: 'Run the build command.',
  }
  const visibleTool: ChatItem = {
    type: 'tool_summary',
    summary: '1 action',
    operations: [
      { tool: 'exec', target: 'Run the build command.', failed: false },
    ],
  }
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, { ...session, category: 'in_progress' }, undefined, [
    hiddenTool,
  ])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, { ...session, category: 'in_progress' }, undefined, [
    hiddenTool,
  ])
  scrollToPosition(scroll, 200)

  setHeight(500)
  renderView(onAction, { ...session, category: 'needs_action' }, undefined, [
    visibleTool,
  ])
  const afterToolBecomesVisible = scroll.scrollTop

  setHeight(600)
  renderView(onAction, { ...session, category: 'needs_action' }, undefined, [
    visibleTool,
    { type: 'assistant', text: 'The next step is ready.' },
  ])

  const snapshot = () => ({
    afterToolBecomesVisible,
    afterNewMessage: scroll.scrollTop,
  })
  expect(snapshot()).toEqual({
    afterToolBecomesVisible: 400,
    afterNewMessage: 500,
  })
})

it('keeps an expanded to-do in view when a new message arrives', () => {
  const notifyResize = stubResizeObserver()
  const todo: ChatItem = {
    type: 'todo',
    seq: 12,
    title: 'Review the deployment sequence',
    detail: Array.from(
      { length: 16 },
      () => 'Check the deployment sequence before moving to the next step.',
    ).join('\n\n'),
    completed: false,
    resolution: null,
    comment: null,
  }
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [todo])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [todo])
  scrollToPosition(scroll, 200)
  const initialBottom = scroll.scrollTop
  const messageElement = requireElement(scroll.lastElementChild)
  act(() => {
    notifyResize(messageElement)
  })

  const expandButton = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.collapsible-text__toggle[aria-expanded="false"]',
    ),
  )
  act(() => {
    expandButton.click()
  })
  setHeight(600)
  act(() => {
    notifyResize(
      messageElement,
      messageElement.getBoundingClientRect().height + 10,
    )
  })
  const afterExpanding = scroll.scrollTop

  setHeight(800)
  renderView(onAction, session, undefined, [
    todo,
    { type: 'assistant', text: 'The next step is ready.' },
  ])

  const snapshot = () => ({
    initialBottom,
    afterExpanding,
    afterNewMessage: scroll.scrollTop,
  })
  expect(snapshot()).toEqual({
    initialBottom: 200,
    afterExpanding: 200,
    afterNewMessage: 200,
  })
})

it.each([
  {
    card: 'to-do',
    original: {
      type: 'todo',
      seq: 12,
      title: 'Review the deployment sequence',
      detail: null,
      completed: false,
      resolution: null,
      comment: null,
    } satisfies ChatItem,
    updated: {
      type: 'todo',
      seq: 12,
      title: 'Review the deployment sequence',
      detail: null,
      folded: true,
      completed: false,
      resolution: null,
      comment: null,
    } satisfies ChatItem,
  },
  {
    card: 'to-do',
    original: {
      type: 'todo',
      seq: 12,
      title: 'Review the deployment sequence',
      detail: null,
      completed: false,
      resolution: null,
      comment: null,
    } satisfies ChatItem,
    updated: {
      type: 'todo',
      seq: 12,
      title: 'Review the deployment sequence',
      detail: null,
      completed: true,
      resolution: 'completed',
      comment: null,
    } satisfies ChatItem,
  },
  {
    card: 'proposal',
    original: proposal,
    updated: {
      ...proposal,
      answer: { choice: 0, comment: null },
      resolved: true,
    },
  },
])(
  'keeps the scroll position when a $card is updated',
  ({ original, updated }) => {
    const onAction = vi.fn(() => Promise.resolve(true))
    renderView(onAction, session, undefined, [original])
    const scroll = requireElement(
      container.querySelector<HTMLDivElement>('.conversation-scroll'),
    )
    const setHeight = mockScrollDimensions(scroll, 300, 100)
    renderView(onAction, session, undefined, [original])
    scrollToPosition(scroll, 200)
    act(() => {
      requireElement(scroll.firstElementChild).dispatchEvent(
        new Event('click', { bubbles: true }),
      )
    })

    setHeight(500)
    renderView(onAction, session, undefined, [updated])

    const snapshot = () => ({ scrollTop: scroll.scrollTop })
    expect(snapshot()).toEqual({ scrollTop: 200 })
  },
)

it.each([
  { position: 'mid-conversation', atBottom: false, nativeAnchoring: false },
  { position: 'mid-conversation', atBottom: false, nativeAnchoring: true },
  { position: 'latest', atBottom: true, nativeAnchoring: false },
  { position: 'latest', atBottom: true, nativeAnchoring: true },
])(
  'keeps a visible row in place when a resolved card is inserted above $position with nativeAnchoring=$nativeAnchoring',
  ({ atBottom, nativeAnchoring }) => {
    stubResizeObserver()
    const visibleIndex = atBottom ? 7 : 3
    const messages: ChatItem[] = Array.from({ length: 8 }, (_, index) => ({
      type: 'assistant',
      id: `fixture-visible-row-${String(index)}`,
      text: `Fixture visible row ${String(index)}`,
    }))
    const resolvedCard: ChatItem = {
      ...proposal,
      answer: { choice: 0, comment: null },
      resolved: true,
    }
    renderConversationMessages(messages, 0)
    const scroll = requireElement(
      container.querySelector<HTMLDivElement>('.conversation-scroll'),
    )
    const setHeight = mockScrollDimensions(scroll, 640, 100)
    mockConversationChildRects(scroll)
    renderConversationMessages(messages.slice(), 0)
    const visibleRow = Array.from(scroll.children).find(
      (child) =>
        child.getAttribute('data-message-id') ===
        `fixture-visible-row-${String(visibleIndex)}`,
    )
    if (!(visibleRow instanceof HTMLElement)) {
      throw new Error('Expected the visible conversation row')
    }
    const initialScrollTop = atBottom ? 540 : 180
    scrollToPosition(scroll, initialScrollTop)
    const visibleRowTop = visibleRow.getBoundingClientRect().top

    setHeight(714)
    if (nativeAnchoring) scroll.scrollTop += 74
    renderConversationMessages(
      [...messages.slice(0, 1), resolvedCard, ...messages.slice(1)],
      0,
    )

    const actual = () => ({
      scrollTop: scroll.scrollTop,
      visibleRowTop: visibleRow.getBoundingClientRect().top,
      atBottom:
        scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight <= 24,
    })
    const expected = {
      scrollTop: initialScrollTop + 74,
      visibleRowTop,
      atBottom,
    }
    expect(actual()).toEqual(expected)
  },
)

it('keeps following the bottom when a reply appears before a queued user message', () => {
  const messages: ChatItem[] = [
    ...Array.from({ length: 7 }, (_, index) => ({
      type: 'assistant' as const,
      id: `fixture-queued-row-${String(index)}`,
      text: `Fixture queued row ${String(index)}`,
    })),
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Queued fixture prompt' }],
      queuedPromptId: 'fixture-queued-prompt',
    },
  ]
  const reply: ChatItem = {
    type: 'assistant',
    id: 'fixture-queued-reply',
    text: 'Fixture reply',
  }
  renderConversationMessages(messages, 0)
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 640, 150)
  mockConversationChildRects(scroll)
  renderConversationMessages(messages.slice(), 0)
  scrollToPosition(scroll, 490)

  setHeight(714)
  renderConversationMessages(
    [...messages.slice(0, 7), reply, ...messages.slice(7)],
    0,
  )

  const actual = () => ({
    scrollTop: scroll.scrollTop,
    atBottom:
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight <= 24,
  })
  const expected = { scrollTop: 564, atBottom: true }
  expect(actual()).toEqual(expected)
})

it('keeps following the bottom when a resolved card and reply arrive together', () => {
  const messages: ChatItem[] = Array.from({ length: 8 }, (_, index) => ({
    type: 'assistant',
    id: `fixture-follow-row-${String(index)}`,
    text: `Fixture follow row ${String(index)}`,
  }))
  const resolvedCard: ChatItem = {
    ...proposal,
    answer: { choice: 0, comment: null },
    resolved: true,
  }
  const firstReply: ChatItem = {
    type: 'assistant',
    id: 'fixture-first-reply',
    text: 'Fixture first reply',
  }
  const nextReply: ChatItem = {
    type: 'assistant',
    id: 'fixture-next-reply',
    text: 'Fixture next reply',
  }
  renderConversationMessages(messages, 0)
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 640, 100)
  mockConversationChildRects(scroll)
  renderConversationMessages(messages.slice(), 0)
  scrollToPosition(scroll, 540)

  setHeight(788)
  renderConversationMessages(
    [...messages.slice(0, 1), resolvedCard, ...messages.slice(1), firstReply],
    0,
  )
  const afterFirstReply = {
    scrollTop: scroll.scrollTop,
    atBottom:
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight <= 24,
  }

  setHeight(862)
  renderConversationMessages(
    [
      ...messages.slice(0, 1),
      resolvedCard,
      ...messages.slice(1),
      firstReply,
      nextReply,
    ],
    0,
  )

  const actual = () => ({
    afterFirstReply,
    afterNextReply: scroll.scrollTop,
  })
  expect(actual()).toEqual({
    afterFirstReply: { scrollTop: 688, atBottom: true },
    afterNextReply: 762,
  })
})

it('keeps a visible row anchored while the older button is visible during card insertion', () => {
  const messages: ChatItem[] = Array.from({ length: 8 }, (_, index) => ({
    type: 'assistant',
    id: `fixture-older-row-${String(index)}`,
    text: `Fixture older row ${String(index)}`,
  }))
  const olderMessages: ChatItem[] = Array.from({ length: 10 }, (_, index) => ({
    type: 'assistant',
    id: `fixture-prepended-row-${String(index)}`,
    text: `Fixture prepended row ${String(index)}`,
  }))
  const resolvedCard: ChatItem = {
    ...proposal,
    answer: { choice: 0, comment: null },
    resolved: true,
  }
  renderConversationMessages(messages, 50)
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 1000, 100)
  mockConversationChildRects(scroll)
  renderConversationMessages(messages.slice(), 50)
  scrollToPosition(scroll, 50)
  const visibleRow = requireElement(
    Array.from(scroll.children).find(
      (child) =>
        child.getAttribute('data-message-id') === 'fixture-older-row-0',
    ) ?? null,
  )
  const visibleRowTop = visibleRow.getBoundingClientRect().top
  const olderButton = requireElement(
    scroll.querySelector<HTMLButtonElement>('.conversation-load-older'),
  )
  const scrollBounds = scroll.getBoundingClientRect()
  const olderButtonVisible =
    olderButton.getBoundingClientRect().top < scrollBounds.bottom &&
    olderButton.getBoundingClientRect().bottom > scrollBounds.top
  act(() => {
    olderButton.click()
  })
  renderConversationMessages(messages.slice(), 50, false, true)

  setHeight(1074)
  renderConversationMessages([resolvedCard, ...messages], 50, false, true)
  const afterCardInsertion = {
    scrollTop: scroll.scrollTop,
    visibleRowTop: visibleRow.getBoundingClientRect().top,
  }

  setHeight(1814)
  renderConversationMessages([...olderMessages, resolvedCard, ...messages], 40)

  const actual = () => ({
    olderButtonVisible,
    afterCardInsertion,
    afterOlderPage: {
      scrollTop: scroll.scrollTop,
      visibleRowTop: visibleRow.getBoundingClientRect().top,
    },
    initialVisibleRowTop: visibleRowTop,
  })
  expect(actual()).toEqual({
    olderButtonVisible: true,
    afterCardInsertion: { scrollTop: 124, visibleRowTop },
    afterOlderPage: { scrollTop: 864, visibleRowTop },
    initialVisibleRowTop: visibleRowTop,
  })
})

it('keeps following the bottom when a message grows after it is added', async () => {
  const notifyResize = stubResizeObserver()
  const onAction = vi.fn(() => Promise.resolve(true))
  const firstMessage: ChatItem = { type: 'assistant', text: 'First message' }
  renderView(onAction, session, undefined, [firstMessage])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [firstMessage])
  scrollToPosition(scroll, 200)

  setHeight(500)
  renderView(onAction, session, undefined, [
    firstMessage,
    { type: 'assistant', text: 'A message with an image' },
  ])
  await act(async () => {
    await Promise.resolve()
  })
  const afterNewMessage = scroll.scrollTop
  const lastMessage = requireElement(scroll.lastElementChild)
  setHeight(700)
  act(() => {
    notifyResize(lastMessage, lastMessage.getBoundingClientRect().height + 10)
  })

  const snapshot = () => ({
    afterNewMessage,
    afterMessageGrowth: scroll.scrollTop,
  })
  expect(snapshot()).toEqual({
    afterNewMessage: 400,
    afterMessageGrowth: 600,
  })
})

it('keeps a native comment resize in place while the pointer is down', () => {
  const notifyResize = stubResizeObserver()
  const todo: ChatItem = {
    type: 'todo',
    seq: 21,
    title: 'Review the release checklist',
    detail: null,
    completed: false,
    resolution: null,
    comment: null,
  }
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [todo])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [todo])
  scrollToPosition(scroll, 200)
  const messageElement = requireElement(scroll.lastElementChild)
  act(() => {
    notifyResize(messageElement)
  })

  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  act(() => {
    comment.dispatchEvent(new Event('pointerdown', { bubbles: true }))
  })
  setHeight(320)
  comment.style.height = '60px'
  act(() => {
    notifyResize(
      messageElement,
      messageElement.getBoundingClientRect().height + 10,
    )
  })
  setHeight(360)
  comment.style.height = '80px'
  act(() => {
    notifyResize(
      messageElement,
      messageElement.getBoundingClientRect().height + 20,
    )
  })
  act(() => {
    window.dispatchEvent(new Event('pointerup'))
  })
  setHeight(380)
  comment.style.height = '90px'
  act(() => {
    notifyResize(
      messageElement,
      messageElement.getBoundingClientRect().height + 30,
    )
  })

  const snapshot = () => ({ scrollTop: scroll.scrollTop })
  expect(snapshot()).toEqual({ scrollTop: 200 })
})

it('keeps following after a textarea text-selection gesture', () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 22,
    title: 'Review the release checklist',
    detail: null,
    completed: false,
    resolution: null,
    comment: null,
  }
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [todo])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [todo])
  scrollToPosition(scroll, 200)

  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  act(() => {
    comment.dispatchEvent(new Event('pointerdown', { bubbles: true }))
  })
  setHeight(500)
  renderView(onAction, session, undefined, [
    todo,
    { type: 'assistant', text: 'The next step is ready.' },
  ])
  act(() => {
    window.dispatchEvent(new Event('pointerup'))
  })

  const snapshot = () => ({ scrollTop: scroll.scrollTop })
  expect(snapshot()).toEqual({ scrollTop: 400 })
})

it('keeps a reader in place when an observed message grows', () => {
  const notifyResize = stubResizeObserver()
  const onAction = vi.fn(() => Promise.resolve(true))
  const message: ChatItem = { type: 'assistant', text: 'A long message' }
  renderView(onAction, session, undefined, [message])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [message])
  scrollToPosition(scroll, 40)
  const lastMessage = requireElement(scroll.lastElementChild)
  act(() => {
    notifyResize(lastMessage)
  })

  setHeight(450)
  act(() => {
    notifyResize(lastMessage, lastMessage.getBoundingClientRect().height + 10)
  })

  const snapshot = () => ({ scrollTop: scroll.scrollTop })
  expect(snapshot()).toEqual({ scrollTop: 40 })
})

it('keeps an attached proposal in place when a new message arrives', async () => {
  const notifyResize = stubResizeObserver()
  const onAction = vi.fn(() => Promise.resolve(true))
  renderView(onAction, session, undefined, [proposal])
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  const setHeight = mockScrollDimensions(scroll, 300, 100)
  renderView(onAction, session, undefined, [proposal])
  scrollToPosition(scroll, 200)
  const lastMessage = requireElement(scroll.lastElementChild)
  act(() => {
    notifyResize(lastMessage)
  })

  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  const dropEvent = new Event('drop', { bubbles: true, cancelable: true })
  Object.defineProperty(dropEvent, 'dataTransfer', {
    value: {
      types: ['Files'],
      files: [new File(['payload'], 'fixture-attachment.bin')],
      dropEffect: 'none',
    },
  })
  act(() => {
    comment.dispatchEvent(dropEvent)
  })
  expect(
    await waitForState(
      () =>
        container.querySelector(
          '.chat-proposal-card .attachment-preview-item span',
        )?.textContent === 'fixture-attachment.bin',
    ),
  ).toBe(true)

  setHeight(600)
  act(() => {
    notifyResize(lastMessage, lastMessage.getBoundingClientRect().height + 10)
  })
  const afterAttachment = scroll.scrollTop
  setHeight(800)
  renderView(onAction, session, undefined, [
    proposal,
    { type: 'assistant', text: 'The next step is ready.' },
  ])

  const snapshot = () => ({
    attachmentName: container.querySelector(
      '.chat-proposal-card .attachment-preview-item span',
    )?.textContent,
    afterAttachment,
    afterNewMessage: scroll.scrollTop,
  })
  expect(snapshot()).toEqual({
    attachmentName: 'fixture-attachment.bin',
    afterAttachment: 200,
    afterNewMessage: 200,
  })
})

it.each([
  { action: 'approve' as const, buttonIndex: 0 },
  { action: 'reject' as const, buttonIndex: 1 },
])('shows the $action error independently', async ({ action, buttonIndex }) => {
  const jsonResponse = (body: unknown, status = 200) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse([
          {
            type: 'permission',
            requestId: 'permission-request-api-test',
            tool: 'Shell',
            description: 'Run the formatter on changed files.',
          },
        ]),
      ),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        message: true,
        answerQuestion: false,
        permission: { approve: true, reject: true },
        interrupt: true,
        openInTerminal: true,
        rewind: false,
      }),
    )
    .mockResolvedValueOnce(
      jsonResponse(
        {
          error:
            'permission request is no longer pending; answer it in the terminal',
        },
        409,
      ),
    )
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 6; index += 1) await Promise.resolve()
  })
  const permissionButtons = () =>
    container.querySelectorAll<HTMLButtonElement>('.permission-actions button')
  act(() => {
    requireElement(permissionButtons().item(buttonIndex)).click()
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const actionRequest = fetcher.mock.calls[2]?.[0]
  const actionRequestUrl =
    typeof actionRequest === 'string'
      ? actionRequest
      : actionRequest instanceof URL
        ? actionRequest.href
        : actionRequest?.url
  const actionRequestBody = fetcher.mock.calls[2]?.[1]?.body
  const expected = JSON.stringify([
    'permission request is no longer pending; answer it in the terminal',
    `/api/sessions/sample-session/permission/${action}`,
    JSON.stringify({ requestId: 'permission-request-api-test' }),
    [
      { label: 'Approve', disabled: false },
      { label: 'Reject', disabled: false },
    ],
  ])
  const buttonStates = Array.from(permissionButtons(), (button) => ({
    label: button.textContent,
    disabled: button.disabled,
  }))
  const actual = JSON.stringify([
    container.querySelector('[role="alert"]')?.textContent,
    actionRequestUrl,
    actionRequestBody,
    buttonStates,
  ])
  expect(actual).toBe(expected)
})

it('keeps a message send error through refreshes until a send succeeds', async () => {
  let refreshConversation: () => void = () => undefined
  let sendCount = 0
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/messages')) {
      sendCount += 1
      return Promise.resolve(
        sendCount === 1
          ? jsonResponse({ error: 'The message could not be sent.' }, 503)
          : jsonResponse({ queuedPromptId: 'fixture-queued-prompt' }),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(jsonResponse(messagesResponse([permission])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  const messageRefreshCount = () =>
    fetcher.mock.calls.filter(
      ([input, init]) =>
        init?.method !== 'POST' && requestUrl(input).includes('/messages?'),
    ).length
  vi.stubGlobal('fetch', fetcher)

  function ConversationHarness() {
    const [refreshKey, setRefreshKey] = useState(0)
    refreshConversation = () => {
      setRefreshKey((current) => current + 1)
    }
    return (
      <ConversationPane
        session={session}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationHarness />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>('textarea')?.disabled ===
      false,
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Retain this prompt')
  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'The message could not be sent.',
  )
  const afterFailedSend = {
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    draft: textarea.value,
  }

  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '.permission-actions button',
        ),
      ),
    )
  })
  const unrelatedActionRefreshCompleted = await waitForState(
    () => messageRefreshCount() === 2,
  )
  const afterUnrelatedAction = {
    completed: unrelatedActionRefreshCompleted,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    draft: textarea.value,
  }

  const refreshCountBeforeExplicitRefresh = messageRefreshCount()
  await act(async () => {
    refreshConversation()
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const explicitRefreshCompleted = await waitForState(
    () => messageRefreshCount() > refreshCountBeforeExplicitRefresh,
  )
  const afterRefresh = {
    completed: explicitRefreshCompleted,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    draft: textarea.value,
  }

  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(
    () => sendCount === 2 && container.querySelector('[role="alert"]') === null,
  )

  const snapshot = () => ({
    afterFailedSend,
    afterUnrelatedAction,
    afterRefresh,
    afterSuccessfulSend: {
      alert: container.querySelector('[role="alert"]')?.textContent ?? null,
      draft: textarea.value,
    },
  })
  expect(snapshot()).toEqual({
    afterFailedSend: {
      alert: 'The message could not be sent.',
      draft: 'Retain this prompt',
    },
    afterUnrelatedAction: {
      completed: true,
      alert: 'The message could not be sent.',
      draft: 'Retain this prompt',
    },
    afterRefresh: {
      completed: true,
      alert: 'The message could not be sent.',
      draft: 'Retain this prompt',
    },
    afterSuccessfulSend: { alert: null, draft: '' },
  })
})

it('shows permission errors alongside a retained message send error', async () => {
  let sendCount = 0
  let permissionRequestCount = 0
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/messages')) {
      sendCount += 1
      return Promise.resolve(
        sendCount === 1
          ? jsonResponse({ error: 'The message could not be sent.' }, 503)
          : jsonResponse({ queuedPromptId: 'fixture-queued-prompt' }),
      )
    }
    if (init?.method === 'POST' && url.endsWith('/permission/approve')) {
      permissionRequestCount += 1
      return Promise.resolve(
        permissionRequestCount === 1
          ? jsonResponse(
              { error: 'The permission could not be approved.' },
              503,
            )
          : jsonResponse({}),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(jsonResponse(messagesResponse([permission])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationPane
          session={session}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>('textarea')?.disabled ===
      false,
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Retain this prompt')
  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'The message could not be sent.',
  )

  const approveButton = () =>
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-permission-card .permission-actions button',
      ),
    )
  await act(async () => userEvent.click(approveButton()))
  await waitForState(
    () =>
      permissionRequestCount === 1 &&
      container.querySelector('[role="alert"]')?.textContent ===
        'The permission could not be approved.',
  )
  const afterFailedApproval =
    container.querySelector('[role="alert"]')?.textContent ?? null

  await act(async () => userEvent.click(approveButton()))
  await waitForState(
    () =>
      permissionRequestCount === 2 &&
      container.querySelector('[role="alert"]')?.textContent ===
        'The message could not be sent.',
  )
  const afterSuccessfulApproval =
    container.querySelector('[role="alert"]')?.textContent ?? null

  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const successfulSendCompleted = await waitForState(
    () => sendCount === 2 && container.querySelector('[role="alert"]') === null,
  )

  const snapshot = () => ({
    afterFailedApproval,
    afterSuccessfulApproval,
    successfulSendCompleted,
  })
  expect(snapshot()).toEqual({
    afterFailedApproval: 'The permission could not be approved.',
    afterSuccessfulApproval: 'The message could not be sent.',
    successfulSendCompleted: true,
  })
})

it('shows an attachment size warning over a retained message send error', async () => {
  let sendCount = 0
  const attachmentSession = { ...session, id: crypto.randomUUID() }
  renderedSessionIds.add(attachmentSession.id)
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/messages')) {
      sendCount += 1
      return Promise.resolve(
        jsonResponse({ error: 'The message could not be sent.' }, 503),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationPane
          session={attachmentSession}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>('textarea')?.disabled ===
      false,
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Retain this prompt')
  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'The message could not be sent.',
  )

  const firstFile = new File(['first'], 'first.bin', {
    type: 'application/octet-stream',
  })
  const limitCrossingFile = new File(['second'], 'limit-crossing.bin', {
    type: 'application/octet-stream',
  })
  Object.defineProperty(firstFile, 'size', { value: 30 * 1024 * 1024 })
  Object.defineProperty(limitCrossingFile, 'size', { value: 21 * 1024 * 1024 })
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [firstFile, limitCrossingFile] },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  const limitWarning =
    'limit-crossing.bin would exceed the 50 MiB attachment limit'
  const warningDisplayed = await waitForState(
    () =>
      container.querySelectorAll('.composer-attachment').length === 2 &&
      container.querySelector('[role="alert"]')?.textContent === limitWarning,
  )

  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '[aria-label="Remove limit-crossing.bin"]',
        ),
      ),
    )
  })
  const retainedErrorRestored = await waitForState(
    () =>
      container.querySelectorAll('.composer-attachment').length === 1 &&
      container.querySelector('[role="alert"]')?.textContent ===
        'The message could not be sent.',
  )

  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    warningDisplayed,
    retainedErrorRestored,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    sendCount,
  })
  expect(snapshot()).toEqual({
    warningDisplayed: true,
    retainedErrorRestored: true,
    alert: 'The message could not be sent.',
    sendCount: 1,
  })
})

it('keeps a retained message error visible after an empty attachment error', async () => {
  let sendCount = 0
  let encodingFailureCount = 0
  const attachmentSession = { ...session, id: crypto.randomUUID() }
  renderedSessionIds.add(attachmentSession.id)
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/messages')) {
      sendCount += 1
      return Promise.resolve(
        jsonResponse({ error: 'The message could not be sent.' }, 503),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationPane
          session={attachmentSession}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>('textarea')?.disabled ===
      false,
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Retain this prompt')
  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'The message could not be sent.',
  )

  const brokenFile = new File(['payload'], 'broken.bin', {
    type: 'application/octet-stream',
  })
  vi.spyOn(Blob.prototype, 'arrayBuffer').mockImplementation(() => {
    encodingFailureCount += 1
    return Promise.reject(new Error(''))
  })
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: { files: [brokenFile] },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  await waitForState(
    () => container.querySelector('.composer-attachment') !== null,
  )
  await waitForState(
    () =>
      container
        .querySelector('.conversation-composer')
        ?.getAttribute('aria-busy') === 'false',
  )

  await act(async () => {
    dispatchKey(textarea, 'Enter')
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const retainedErrorAfterEncodingFailure = await waitForState(
    () =>
      encodingFailureCount > 0 &&
      container.querySelector('[role="alert"]')?.textContent ===
        'The message could not be sent.',
  )

  const snapshot = () => ({
    retainedErrorAfterEncodingFailure,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    encodingFailed: encodingFailureCount > 0,
    sendCount,
  })
  expect(snapshot()).toEqual({
    retainedErrorAfterEncodingFailure: true,
    alert: 'The message could not be sent.',
    encodingFailed: true,
    sendCount: 1,
  })
})

it('keeps a permission error until the same request succeeds', async () => {
  let permissionRequestCount = 0
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/permission/approve')) {
      permissionRequestCount += 1
      return Promise.resolve(
        permissionRequestCount === 1
          ? jsonResponse(
              { error: 'The permission could not be approved.' },
              503,
            )
          : jsonResponse({}),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(
        jsonResponse(messagesResponse([permission, otherPermission])),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationPane
          session={session}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () =>
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-permission-card .permission-actions button',
      ).length === 4 &&
      Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          '.chat-permission-card .permission-actions button',
        ),
      ).every((button) => !button.disabled),
  )
  const approveButtons = () =>
    container.querySelectorAll<HTMLButtonElement>(
      '.chat-permission-card .permission-actions button',
    )
  await act(async () => {
    await userEvent.click(requireElement(approveButtons().item(0)))
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'The permission could not be approved.',
  )
  const afterFailedRequest =
    container.querySelector('[role="alert"]')?.textContent ?? null

  await act(async () => {
    await userEvent.click(requireElement(approveButtons().item(2)))
  })
  const unrelatedRequestCompleted = await waitForState(
    () =>
      permissionRequestCount === 2 &&
      fetcher.mock.calls.filter(
        ([input, init]) =>
          init?.method !== 'POST' && requestUrl(input).includes('/messages?'),
      ).length === 2,
  )
  const afterDifferentRequestSucceeded = {
    completed: unrelatedRequestCompleted,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
  }

  await act(async () => {
    await userEvent.click(requireElement(approveButtons().item(0)))
  })
  const sameRequestCompleted = await waitForState(
    () =>
      permissionRequestCount === 3 &&
      container.querySelector('[role="alert"]') === null,
  )

  const snapshot = () => ({
    afterFailedRequest,
    afterDifferentRequestSucceeded,
    afterSameRequestSucceeded: sameRequestCompleted,
  })
  expect(snapshot()).toEqual({
    afterFailedRequest: 'The permission could not be approved.',
    afterDifferentRequestSucceeded: {
      completed: true,
      alert: 'The permission could not be approved.',
    },
    afterSameRequestSucceeded: true,
  })
})

it('clears a proposal error after an edited answer succeeds', async () => {
  let answerCount = 0
  const answerComments: string[] = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/proposals/3/answer')) {
      answerCount += 1
      if (typeof init.body === 'string') {
        const body: unknown = JSON.parse(init.body)
        if (typeof body === 'object' && body !== null) {
          const comment = 'comment' in body ? body.comment : undefined
          if (typeof comment === 'string') answerComments.push(comment)
        }
      }
      return Promise.resolve(
        answerCount === 1
          ? jsonResponse(
              { error: 'The proposal answer could not be saved.' },
              503,
            )
          : jsonResponse({}),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(jsonResponse(messagesResponse([proposal])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationPane
          session={session}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () => container.querySelector('.chat-proposal-comment') !== null,
  )
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  setTextareaValue(comment, 'First answer')
  act(() => {
    requireElement(
      container.querySelector<HTMLInputElement>('.chat-proposal-option input'),
    ).click()
  })
  const submit = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.chat-proposal-actions .aw-button--primary',
    ),
  )
  await act(async () => {
    await userEvent.click(submit)
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'The proposal answer could not be saved.',
  )
  const afterFailedAnswer =
    container.querySelector('[role="alert"]')?.textContent ?? null

  const updatedComment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  setTextareaValue(updatedComment, 'Revised answer')
  const updatedSubmit = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.chat-proposal-actions .aw-button--primary',
    ),
  )
  await act(async () => userEvent.click(updatedSubmit))
  const editedAnswerCompleted = await waitForState(
    () =>
      answerCount === 2 && container.querySelector('[role="alert"]') === null,
  )

  const snapshot = () => ({
    afterFailedAnswer,
    editedAnswerCompleted,
    submittedComments: answerComments,
  })
  expect(snapshot()).toEqual({
    afterFailedAnswer: 'The proposal answer could not be saved.',
    editedAnswerCompleted: true,
    submittedComments: ['First answer', 'Revised answer'],
  })
})

it('clears a todo error after a retry with an edited comment succeeds', async () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 4,
    title: 'Check a side column',
    detail: 'Confirm the panel closes after resolution.',
    completed: false,
    resolution: null,
    comment: null,
  }
  let resolutionCount = 0
  const submittedComments: string[] = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (init?.method === 'POST' && url.endsWith('/todos/4/resolve')) {
      resolutionCount += 1
      if (typeof init.body === 'string') {
        const body: unknown = JSON.parse(init.body)
        if (typeof body === 'object' && body !== null && 'comment' in body) {
          const comment = body.comment
          if (typeof comment === 'string') submittedComments.push(comment)
        }
      }
      return Promise.resolve(
        resolutionCount === 1
          ? jsonResponse({ error: 'The todo could not be resolved.' }, 503)
          : jsonResponse({}),
      )
    }
    if (url.includes('/messages?')) {
      return Promise.resolve(jsonResponse(messagesResponse([todo])))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationPane
          session={session}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () => container.querySelector('.chat-todo-comment') !== null,
  )
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  setTextareaValue(comment, 'First resolution')
  const markDone = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.chat-todo-footer .aw-button--primary',
    ),
  )
  await act(async () => userEvent.click(markDone))
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'The todo could not be resolved.',
  )
  const afterFailedResolution =
    container.querySelector('[role="alert"]')?.textContent ?? null

  const updatedComment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  setTextareaValue(updatedComment, 'Revised resolution')
  const updatedMarkDone = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.chat-todo-footer .aw-button--primary',
    ),
  )
  await act(async () => userEvent.click(updatedMarkDone))
  const editedResolutionCompleted = await waitForState(
    () =>
      resolutionCount === 2 &&
      container.querySelector('[role="alert"]') === null,
  )

  const snapshot = () => ({
    afterFailedResolution,
    editedResolutionCompleted,
    submittedComments,
  })
  expect(snapshot()).toEqual({
    afterFailedResolution: 'The todo could not be resolved.',
    editedResolutionCompleted: true,
    submittedComments: ['First resolution', 'Revised resolution'],
  })
})

it.each([
  {
    action: 'approve' as const,
    pendingLabel: 'Approving…',
    sentMessage: 'Approval sent. Waiting for Claude Code…',
  },
  {
    action: 'reject' as const,
    pendingLabel: 'Rejecting…',
    sentMessage: 'Rejection sent. Waiting for Claude Code…',
  },
])(
  'keeps a successful permission $action pending until it resolves',
  async ({ action, pendingLabel, sentMessage }) => {
    const jsonResponse = (body: unknown) =>
      new Response(JSON.stringify(body), {
        headers: { 'Content-Type': 'application/json' },
      })
    let completeAction: ((response: Response) => void) | undefined
    const completePendingAction = (response: Response) => {
      const resolve = completeAction
      if (resolve === undefined) {
        throw new Error('Expected a pending action request')
      }
      resolve(response)
    }
    const unavailableActions: SessionActions = {
      ...actions,
      permission: { approve: false, reject: false },
    }
    const fetcher = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(jsonResponse(messagesResponse([permission])))
      .mockResolvedValueOnce(jsonResponse(actions))
      .mockImplementationOnce(
        () =>
          new Promise<Response>((resolve) => {
            completeAction = resolve
          }),
      )
      .mockResolvedValueOnce(jsonResponse(messagesResponse([permission])))
      .mockResolvedValueOnce(jsonResponse(actions))
      .mockResolvedValueOnce(jsonResponse(messagesResponse([permission])))
      .mockResolvedValueOnce(jsonResponse(unavailableActions))
      .mockResolvedValueOnce(jsonResponse(messagesResponse([])))
      .mockResolvedValueOnce(jsonResponse(unavailableActions))
    vi.stubGlobal('fetch', fetcher)
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />,
      )
    })
    await act(async () => {
      for (let index = 0; index < 8; index += 1) await Promise.resolve()
    })

    act(() => {
      requireElement(
        container.querySelectorAll<HTMLButtonElement>(
          '.permission-actions button',
        )[action === 'approve' ? 0 : 1] ?? null,
      ).click()
    })
    const duringRequest = {
      labels: Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          '.permission-actions button',
        ),
      ).map((button) => button.textContent),
      disabled: Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          '.permission-actions button',
        ),
      ).map((button) => button.disabled),
    }

    completePendingAction(new Response(null, { status: 204 }))
    await act(async () => {
      for (let index = 0; index < 12; index += 1) await Promise.resolve()
    })
    const afterSuccess = {
      labels: Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          '.permission-actions button',
        ),
      ).map((button) => button.textContent),
      disabled: Array.from(
        container.querySelectorAll<HTMLButtonElement>(
          '.permission-actions button',
        ),
      ).map((button) => button.disabled),
      status:
        container.querySelector('.permission-action-status')?.textContent ??
        null,
    }
    const actionRequest = fetcher.mock.calls[2]?.[0]
    const actionRequestUrl =
      typeof actionRequest === 'string'
        ? actionRequest
        : actionRequest instanceof URL
          ? actionRequest.href
          : actionRequest?.url

    act(() => {
      root?.render(
        <ConversationPane
          session={session}
          refreshKey={1}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />,
      )
    })
    await act(async () => {
      for (let index = 0; index < 12; index += 1) await Promise.resolve()
    })
    const afterCapabilityDisappears = {
      permissionCard: container.querySelector('.chat-permission-card') !== null,
      permissionButtons: container.querySelectorAll(
        '.permission-actions button',
      ).length,
      status:
        container.querySelector('.permission-action-status')?.textContent ??
        null,
    }

    act(() => {
      root?.render(
        <ConversationPane
          session={session}
          refreshKey={2}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />,
      )
    })
    await act(async () => {
      for (let index = 0; index < 12; index += 1) await Promise.resolve()
    })

    const snapshot = () => ({
      duringRequest,
      afterSuccess,
      actionRequestUrl,
      afterCapabilityDisappears,
      afterCardDisappears: {
        permissionCard: container.querySelector('.chat-permission-card'),
        status:
          container.querySelector('.permission-action-status')?.textContent ??
          null,
      },
    })
    expect(snapshot()).toEqual({
      duringRequest: {
        labels:
          action === 'approve'
            ? [pendingLabel, 'Reject']
            : ['Approve', pendingLabel],
        disabled: [true, true],
      },
      afterSuccess: {
        labels: ['Approve', 'Reject'],
        disabled: [true, true],
        status: sentMessage,
      },
      actionRequestUrl: `/api/sessions/sample-session/permission/${action}`,
      afterCapabilityDisappears: {
        permissionCard: true,
        permissionButtons: 0,
        status: null,
      },
      afterCardDisappears: { permissionCard: null, status: null },
    })
  },
)

it('shows an HTTP status when the initial messages response has no body', async () => {
  const actionsResponse = new Response(
    JSON.stringify({
      message: true,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: true,
      rewind: false,
    }),
    { headers: { 'Content-Type': 'application/json' } },
  )
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      new Response('', { status: 404, statusText: 'Not Found' }),
    )
    .mockResolvedValueOnce(actionsResponse)
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
  })

  const actual = JSON.stringify([
    container.querySelector('[role="alert"]')?.textContent,
    container.querySelector('.conversation-status')?.textContent,
  ])
  const expected = JSON.stringify(['Not Found', 'No messages yet.'])
  expect(actual).toBe(expected)
})

it('reloads the selected conversation when the session feed changes', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(
          [{ type: 'assistant', text: 'Before update' }],
          [
            {
              id: 'fixture-task-one',
              description: 'Watch the build pipeline',
              elapsedSeconds: 18,
              kind: 'background_task',
            },
          ],
        ),
      ),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        message: true,
        answerQuestion: false,
        interrupt: true,
        openInTerminal: true,
        rewind: false,
      }),
    )
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'After update' }]),
      ),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        message: true,
        answerQuestion: false,
        interrupt: true,
        openInTerminal: true,
        rewind: false,
      }),
    )
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
  })
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={1}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
  })

  const snapshot = () => ({
    transcript: container.querySelector('.chat-assistant-message')?.textContent,
    backgroundTasks: container.querySelector(
      '.conversation-status-band-tasks summary',
    )?.textContent,
    requestCount: fetcher.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    transcript: 'After update',
    backgroundTasks: undefined,
    requestCount: 4,
  })
})

it.each([
  { name: 'is 340px wide in a wide pane', paneWidth: 900, overlayWidth: 340 },
  {
    name: 'fills a pane narrower than 340px',
    paneWidth: 300,
    overlayWidth: 'row',
  },
])('the desktop session info column $name', ({ paneWidth, overlayWidth }) => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => new Promise<Response>(() => undefined)),
  )
  container.style.width = `${String(paneWidth)}px`
  root = createRoot(container)
  const renderPane = (sessionInfoOpen: boolean) => {
    act(() => {
      root?.render(
        <ConversationPane
          session={session}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
          sessionInfoOpen={sessionInfoOpen}
        />,
      )
    })
  }
  const rect = (selector: string) =>
    requireElement(container.querySelector(selector)).getBoundingClientRect()
  renderPane(false)
  const closedWidth = rect('.session-view-panel-stack-body').width
  renderPane(true)
  const row = rect('.session-view-panel-stack-row')
  const overlay = rect('.session-info-overlay')

  const snapshot = () => ({
    dotColumnWidth: rect('.session-view-panel-stack-aside').width,
    overlayWidth: overlay.width === row.width ? 'row' : overlay.width,
    overlayRightGap: row.right - overlay.right,
    conversationWidthChange:
      rect('.session-view-panel-stack-body').width - closedWidth,
  })
  expect(snapshot()).toEqual({
    dotColumnWidth: 44,
    overlayWidth,
    overlayRightGap: 0,
    conversationWidthChange: 0,
  })
})

it('keeps the hovered session info while its merge confirmation is open', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  vi.stubGlobal(
    'fetch',
    vi
      .fn<typeof fetch>(() => new Promise<Response>(() => undefined))
      .mockResolvedValueOnce(jsonResponse(messagesResponse([])))
      .mockResolvedValueOnce(jsonResponse(actions)),
  )
  const pullRequest = {
    number: 42,
    state: 'Open' as const,
    owner: 'example-org',
    repo: 'example-service',
    title: 'Update service behavior',
    url: 'https://github.com/example-org/example-service/pull/42',
    headSha: 'fixture-head-sha',
    ciState: 'Successful' as const,
    isCurrentBranch: true,
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, pullRequest, pullRequests: [pullRequest] }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const pointer = (type: 'pointerenter' | 'pointerleave') => {
    act(() => {
      requireElement(
        container.querySelector('.session-info-column'),
      ).dispatchEvent(new PointerEvent(type, { pointerType: 'mouse' }))
    })
  }

  pointer('pointerenter')
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.session-pr-rows button[aria-label^="Merge PR #42"]',
      ),
    ).click()
  })
  pointer('pointerleave')

  const snapshot = () => ({
    confirmation: document.querySelector('[role="alertdialog"]') !== null,
    column: container.querySelector('.session-info') !== null,
  })
  expect(snapshot()).toEqual({ confirmation: true, column: true })
})

it.each([
  {
    name: 'closes only an overlaid session info',
    pinned: false,
    escaped: { column: false, pendingPanel: true },
  },
  {
    name: 'closes only the pending list with a pinned session info',
    pinned: true,
    escaped: { column: true, pendingPanel: false },
  },
])('$name on Escape inside the column', async ({ pinned, escaped }) => {
  if (pinned) {
    const { innerWidth, innerHeight } = window
    await page.viewport(1280, 800)
    window.localStorage.setItem('agent-watch:session-info-pinned', 'true')
    onTestFinished(async () => {
      window.localStorage.removeItem('agent-watch:session-info-pinned')
      await page.viewport(innerWidth, innerHeight)
    })
  }
  const pendingCard: PendingCard = {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: { ...proposal, createdAt: '2026-01-01T00:00:00Z' },
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) =>
      Promise.resolve(
        requestUrl(input).split('?')[0]?.endsWith('/messages') === true
          ? jsonResponse(
              messagesResponse([proposal], [], {
                start: 0,
                total: 1,
                hasUnansweredProposal: true,
                pendingDescendantCards: [pendingCard],
              }),
            )
          : jsonResponse(actions),
      ),
    ),
  )
  function SessionInfoHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    return (
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen={sessionInfoOpen}
        onToggleSessionInfo={() => {
          setSessionInfoOpen((open) => !open)
        }}
      />
    )
  }
  root = createRoot(container)
  act(() => root?.render(<SessionInfoHarness />))
  await openPendingCards()
  const state = () => ({
    column: container.querySelector('.session-info') !== null,
    pendingPanel: container.querySelector('.pending-cards-panel') !== null,
  })

  act(() => {
    requireElement(
      container.querySelector<HTMLElement>(
        pinned ? '.session-info' : '.session-info-dots',
      ),
    )[pinned ? 'focus' : 'click']()
  })
  const open = state()
  dispatchKeyInAct(document.activeElement ?? document.body, 'Escape')

  const snapshot = () => ({ open, escaped: state() })
  expect(snapshot()).toEqual({
    open: { column: true, pendingPanel: true },
    escaped,
  })
})

it('does not leave the session info shown after ⌘. in a full screen web UI', () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => new Promise<Response>(() => undefined)),
  )
  const webUi = {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/',
  }
  function SessionInfoHarness() {
    const [sessionInfoOpen, setSessionInfoOpen] = useState(false)
    const toggle = () => {
      setSessionInfoOpen((open) => !open)
    }
    return (
      <>
        <ConversationPane
          session={{ ...session, webUis: [webUi] }}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
          sessionInfoOpen={sessionInfoOpen}
          onToggleSessionInfo={toggle}
        />
        {/* Stands in for the ⌘. shortcut. */}
        <button type="button" aria-label="Shortcut" onClick={toggle} />
      </>
    )
  }
  const click = (selector: string) => {
    act(() => {
      requireElement(container.querySelector<HTMLElement>(selector)).click()
    })
  }
  const state = () => ({
    fullScreen:
      container.querySelector('.web-ui-pane[data-full-screen]') !== null,
    column: container.querySelector('.session-info') !== null,
  })
  root = createRoot(container)
  act(() => root?.render(<SessionInfoHarness />))
  act(() => {
    requireElement(
      [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(
        (tab) => tab.textContent.includes(webUi.name),
      ) ?? null,
    ).click()
  })
  click('button[aria-label="Full screen"]')

  click('[aria-label="Shortcut"]')
  const pressed = state()
  click('button[aria-label="Exit full screen"]')
  const exited = state()
  click('[aria-label="Shortcut"]')

  const snapshot = () => ({ pressed, exited, pressedAgain: state() })
  expect(snapshot()).toEqual({
    pressed: { fullScreen: true, column: false },
    exited: { fullScreen: false, column: false },
    pressedAgain: { fullScreen: false, column: true },
  })
})

it('keeps conversation DOM connected while toggling the session info', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const stableMessages = messagesResponse([
    { type: 'assistant', text: 'Stable conversation message' },
  ])
  const stableActions = {
    message: true,
    answerQuestion: false,
    interrupt: true,
    openInTerminal: true,
    rewind: false,
  }
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(jsonResponse(stableMessages))
    .mockResolvedValueOnce(jsonResponse(stableActions))
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderConversation = (sessionInfoOpen: boolean, refreshKey: number) => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen={sessionInfoOpen}
      />,
    )
  }
  act(() => {
    renderConversation(false, 0)
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const retainedMessage = requireElement(
    container.querySelector('.chat-assistant-message'),
  )

  act(() => {
    renderConversation(true, 0)
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const sameMessageAfterOpening =
    retainedMessage.isConnected &&
    container.querySelector('.chat-assistant-message') === retainedMessage

  act(() => {
    renderConversation(false, 0)
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const sameMessageAfterClosing =
    retainedMessage.isConnected &&
    container.querySelector('.chat-assistant-message') === retainedMessage

  const actual = JSON.stringify([
    sameMessageAfterOpening,
    sameMessageAfterClosing,
    fetcher.mock.calls.length,
  ])
  const expected = JSON.stringify([true, true, 2])
  expect(actual).toBe(expected)
})

it('keeps the conversation and focused draft while a feed refresh is pending', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse([
          { type: 'assistant', text: 'Current conversation' },
          question,
          {
            type: 'permission',
            requestId: 'permission-request-refresh',
            tool: 'Shell',
            description: 'Run the project formatter.',
          },
        ]),
      ),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        message: true,
        answerQuestion: true,
        permission: { approve: true, reject: true },
        interrupt: true,
        openInTerminal: true,
        rewind: false,
      }),
    )
    .mockImplementation(() => new Promise<Response>(() => undefined))
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
    await Promise.resolve()
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Draft during refresh')
  act(() => {
    textarea.focus()
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={1}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })

  const snapshot = () => ({
    sameComposer: textarea === container.querySelector('textarea'),
    composerValue: textarea.value,
    composerDisabled: textarea.disabled,
    composerFocused: document.activeElement === textarea,
    transcript: container.querySelector('.chat-assistant-message')?.textContent,
    questionChoiceDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button',
      ),
      (button) => button.disabled,
    ),
    permissionButtonsDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.permission-actions button',
      ),
      (button) => button.disabled,
    ),
    conversationStatus: container.querySelector('.conversation-status')
      ?.textContent,
    requestsStarted: fetcher.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    sameComposer: true,
    composerValue: 'Draft during refresh',
    composerDisabled: false,
    composerFocused: true,
    transcript: 'Current conversation',
    questionChoiceDisabled: [false, false],
    permissionButtonsDisabled: [false, false],
    conversationStatus: undefined,
    requestsStarted: 4,
  })
})

it('shows terminal switch progress and success without reloading messages', async () => {
  let resolveFocus: ((response: Response) => void) | undefined
  const focusResponse = new Promise<Response>((resolve) => {
    resolveFocus = resolve
  })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(messagesResponse([question, permission])),
    )
    .mockResolvedValueOnce(jsonResponse(codexTerminalActions))
    .mockReturnValueOnce(focusResponse)
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, engine: 'codex' }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const initialLiveRegions = Array.from(
    container.querySelectorAll('.conversation-terminal-action-status'),
  )

  const terminalButtons = () =>
    Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.conversation-open-in-terminal button',
      ),
    )
  act(() => {
    terminalButtons()[0]?.click()
  })
  const pendingSnapshot = () => ({
    feedback: terminalFeedback(),
    disabled: terminalButtons().map((button) => button.disabled),
  })
  const pending = pendingSnapshot()

  await act(async () => {
    resolveFocus?.(new Response(null, { status: 204 }))
    await focusResponse
  })
  const successSnapshot = () => ({
    feedback: terminalFeedback(),
    requests: fetcher.mock.calls.map(([url]) => url),
    liveRegions: initialLiveRegions.map((element, index) => ({
      sameElement:
        element ===
        container.querySelectorAll('.conversation-terminal-action-status')[
          index
        ],
      role: element.getAttribute('role'),
      ariaLive: element.getAttribute('aria-live'),
      ariaAtomic: element.getAttribute('aria-atomic'),
      ariaHidden: element.getAttribute('aria-hidden'),
    })),
    announcementCount: container.querySelectorAll(
      '.conversation-terminal-action-status[role="status"][aria-live="polite"]',
    ).length,
  })
  const success = successSnapshot()
  const snapshot = () => ({ pending, success })
  const expected = {
    pending: {
      feedback: ['Switching tmux…', 'Switching tmux…', 'Switching tmux…'],
      disabled: [true, true, true],
    },
    success: {
      feedback: [
        'Tmux switched to this session.',
        'Tmux switched to this session.',
        'Tmux switched to this session.',
      ],
      requests: [
        '/api/sessions/sample-session/messages?limit=100',
        '/api/sessions/sample-session/actions',
        '/api/sessions/sample-session/focus',
      ],
      liveRegions: [
        {
          sameElement: true,
          role: 'status',
          ariaLive: 'polite',
          ariaAtomic: 'true',
          ariaHidden: null,
        },
        {
          sameElement: true,
          role: null,
          ariaLive: null,
          ariaAtomic: null,
          ariaHidden: 'true',
        },
        {
          sameElement: true,
          role: null,
          ariaLive: null,
          ariaAtomic: null,
          ariaHidden: 'true',
        },
      ],
      announcementCount: 1,
    },
  }
  expect(snapshot()).toEqual(expected)
})

it('shows the server reason beside every terminal action when switching fails', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(messagesResponse([question, permission])),
    )
    .mockResolvedValueOnce(jsonResponse(codexTerminalActions))
    .mockResolvedValueOnce(
      jsonResponse({ error: 'The terminal session is unavailable.' }, 503),
    )
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, engine: 'codex' }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-open-in-terminal button')
      ?.click()
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    feedback: terminalFeedback(),
    requests: fetcher.mock.calls.map(([url]) => url),
  })
  expect(snapshot()).toEqual({
    feedback: [
      'Could not switch tmux: The terminal session is unavailable.',
      'Could not switch tmux: The terminal session is unavailable.',
      'Could not switch tmux: The terminal session is unavailable.',
    ],
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/focus',
    ],
  })
})

it('ignores a terminal result after the conversation switches sessions', async () => {
  let resolveFocus: ((response: Response) => void) | undefined
  const focusResponse = new Promise<Response>((resolve) => {
    resolveFocus = resolve
  })
  const fetcher = vi.fn<typeof fetch>().mockImplementation((input) => {
    const url =
      typeof input === 'string'
        ? input
        : input instanceof URL
          ? input.href
          : input.url
    if (url.split('?')[0]?.endsWith('/messages') === true) {
      return Promise.resolve(
        jsonResponse(messagesResponse([question, permission])),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(codexTerminalActions))
    }
    return focusResponse
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, engine: 'codex' }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-open-in-terminal button')
      ?.click()
  })
  act(() => {
    root?.render(
      <ConversationPane
        session={{
          ...session,
          id: 'next-session',
          title: 'A later session',
          engine: 'codex',
        }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await act(async () => {
    resolveFocus?.(new Response(null, { status: 204 }))
    await focusResponse
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    feedback: terminalFeedback(),
    requests: fetcher.mock.calls.map(([url]) => url),
  })
  expect(snapshot()).toEqual({
    feedback: [],
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/focus',
      '/api/sessions/next-session/messages?limit=100',
      '/api/sessions/next-session/actions',
    ],
  })
})

it('hides successful terminal feedback after three seconds', async () => {
  vi.useFakeTimers()
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(messagesResponse([question, permission])),
    )
    .mockResolvedValueOnce(jsonResponse(codexTerminalActions))
    .mockResolvedValueOnce(new Response(null, { status: 204 }))
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, engine: 'codex' }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-open-in-terminal button')
      ?.click()
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const visibleFeedback = terminalFeedback()
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3_000)
  })

  const snapshot = () => ({
    visibleFeedback,
    feedbackAfterTimeout: terminalFeedback(),
    requests: fetcher.mock.calls.map(([url]) => url),
  })
  expect(snapshot()).toEqual({
    visibleFeedback: [
      'Tmux switched to this session.',
      'Tmux switched to this session.',
      'Tmux switched to this session.',
    ],
    feedbackAfterTimeout: [],
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/focus',
    ],
  })
})

it('clears terminal feedback timers when the session changes or unmounts', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  const fetcher = vi.fn<typeof fetch>().mockImplementation((input) => {
    const url =
      typeof input === 'string'
        ? input
        : input instanceof URL
          ? input.href
          : input.url
    if (url.split('?')[0]?.endsWith('/messages') === true) {
      return Promise.resolve(
        jsonResponse(messagesResponse([question, permission])),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(codexTerminalActions))
    }
    return Promise.resolve(new Response(null, { status: 204 }))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={{ ...session, engine: 'codex' }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const baselineTimers = vi.getTimerCount()
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-open-in-terminal button')
      ?.click()
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const timersAfterFirstSuccess = vi.getTimerCount() - baselineTimers

  act(() => {
    root?.render(
      <ConversationPane
        session={{
          ...session,
          id: 'next-session',
          title: 'A later session',
          engine: 'codex',
        }}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const timersAfterSessionSwitch = vi.getTimerCount() - baselineTimers
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-open-in-terminal button')
      ?.click()
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const timersBeforeUnmount = vi.getTimerCount() - baselineTimers
  act(() => {
    root?.unmount()
  })
  root = null

  const snapshot = () => ({
    timersAfterFirstSuccess,
    timersAfterSessionSwitch,
    timersBeforeUnmount,
    timersAfterUnmount: vi.getTimerCount() - baselineTimers,
  })
  expect(snapshot()).toEqual({
    timersAfterFirstSuccess: 1,
    timersAfterSessionSwitch: 0,
    timersBeforeUnmount: 1,
    timersAfterUnmount: 0,
  })
})

it('keeps question and permission actions active after a refresh error', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse([
          question,
          {
            type: 'permission',
            requestId: 'permission-request-refresh-error',
            tool: 'Shell',
            description: 'Run the project formatter.',
          },
        ]),
      ),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        message: true,
        answerQuestion: true,
        permission: { approve: true, reject: true },
        interrupt: true,
        openInTerminal: true,
        rewind: false,
      }),
    )
    .mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'Messages unavailable' }), {
        status: 503,
        headers: { 'Content-Type': 'application/json' },
      }),
    )
    .mockResolvedValueOnce(
      jsonResponse({
        message: true,
        answerQuestion: true,
        permission: { approve: true, reject: true },
        interrupt: true,
        openInTerminal: true,
        rewind: false,
      }),
    )
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={1}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    questionChoiceDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button',
      ),
      (button) => button.disabled,
    ),
    permissionButtonsDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.permission-actions button',
      ),
      (button) => button.disabled,
    ),
    error: container.querySelector('[role="alert"]')?.textContent,
    requestCount: fetcher.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    questionChoiceDisabled: [false, false],
    permissionButtonsDisabled: [false, false],
    error: 'Messages unavailable',
    requestCount: 4,
  })
})

it('keeps unchanged message DOM nodes across a conversation refresh', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const messages: ChatItem[] = [
    { type: 'assistant', text: 'The conversation is unchanged.' },
  ]
  const sessions: Session[] = []
  const onSelectSession = () => undefined
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(jsonResponse(messagesResponse(messages)))
    .mockResolvedValueOnce(jsonResponse(actions))
    .mockResolvedValueOnce(jsonResponse(messagesResponse(messages)))
    .mockResolvedValueOnce(jsonResponse(actions))
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        sessions={sessions}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={onSelectSession}
      />,
    )
  })
  await waitForState(
    () => container.querySelector('.chat-assistant-message') !== null,
  )
  const assistantMessage = requireElement(
    container.querySelector('.chat-assistant-message'),
  )

  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        sessions={sessions}
        refreshKey={1}
        sessionTreeRefreshKey={0}
        onSelectSession={onSelectSession}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    sameMessageNode:
      assistantMessage === container.querySelector('.chat-assistant-message'),
    messageText: container.querySelector('.chat-assistant-message')
      ?.textContent,
    requestCount: fetcher.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    sameMessageNode: true,
    messageText: 'The conversation is unchanged.',
    requestCount: 4,
  })
})

it('refetches messages from transcript events without a session revision change', async () => {
  const eventSources: FakeTranscriptEventSource[] = []
  vi.stubGlobal(
    'EventSource',
    class extends FakeTranscriptEventSource {
      constructor(url: string) {
        super(url)
        eventSources.push(this)
      }
    },
  )
  const messageResponses: Array<(response: Response) => void> = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      return new Promise<Response>((resolve) => {
        messageResponses.push(resolve)
      })
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  const initialRequestStarted = await waitForState(
    () => messageResponses.length === 1 && eventSources.length === 1,
  )
  if (!initialRequestStarted) {
    throw new Error('Expected the conversation and transcript event requests')
  }
  const initialResponse = messageResponses[0]
  const eventSource = eventSources[0]
  if (initialResponse === undefined || eventSource === undefined) {
    throw new Error('Expected the initial message response and event source')
  }
  await act(async () => {
    initialResponse(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'First message.' }]),
      ),
    )
    await Promise.resolve()
  })
  const initialMessageLoaded = await waitForState(
    () =>
      container.querySelector('.chat-assistant-message')?.textContent ===
      'First message.',
  )
  if (!initialMessageLoaded) throw new Error('Expected the initial message')

  act(() => {
    eventSource.emitMessage()
    eventSource.emitMessage()
  })
  const transcriptRefreshStarted = await waitForState(
    () => messageResponses.length === 2,
  )
  if (!transcriptRefreshStarted) {
    throw new Error('Expected the transcript event to refetch messages')
  }
  const transcriptResponse = messageResponses[1]
  if (transcriptResponse === undefined) {
    throw new Error('Expected the transcript refresh response')
  }
  await act(async () => {
    transcriptResponse(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'Final message.' }]),
      ),
    )
    await Promise.resolve()
  })
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 150))
  })
  const visibleMessages = Array.from(
    container.querySelectorAll('.chat-assistant-message'),
    (element) => element.textContent,
  )
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    value: 'hidden',
  })
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'))
  })
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    value: 'visible',
  })
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'))
  })
  const reconnectedEventSource = eventSources[1]
  if (reconnectedEventSource === undefined) {
    throw new Error('Expected the transcript event source to reconnect')
  }
  act(() => {
    reconnectedEventSource.emitMessage()
    root?.unmount()
    root = null
  })
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 150))
  })

  const snapshot = () => ({
    sourceUrl: eventSource.url,
    sourceUrls: eventSources.map((source) => source.url),
    sourcesClosed: eventSources.map((source) => source.closed),
    messageRequests: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.includes('/messages?')),
    visibleMessages,
  })
  expect(snapshot()).toEqual({
    sourceUrl: '/api/sessions/sample-session/messages/events',
    sourceUrls: [
      '/api/sessions/sample-session/messages/events',
      '/api/sessions/sample-session/messages/events',
    ],
    sourcesClosed: [true, true],
    messageRequests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?from=0',
    ],
    visibleMessages: ['Final message.'],
  })
})

it('loads only the latest page initially and refreshes from the loaded start', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const firstInitialMessage: ChatItem = {
    type: 'assistant',
    text: 'Loaded message one.',
  }
  const initialMessages = [
    firstInitialMessage,
    { type: 'assistant', text: 'Loaded message two.' },
  ] satisfies ChatItem[]
  const refreshedMessages = [
    firstInitialMessage,
    { type: 'assistant', text: 'Loaded message two updated.' },
    { type: 'assistant', text: 'New message.' },
  ] satisfies ChatItem[]
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(initialMessages, [], { start: 8, total: 10 }),
      ),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(refreshedMessages, [], { start: 8, total: 11 }),
      ),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  const renderConversation = (refreshKey: number) => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  }
  act(() => {
    renderConversation(0)
  })
  await waitForState(
    () => container.querySelector('.chat-assistant-message') !== null,
  )
  const retainedMessage = requireElement(
    container.querySelector('.chat-assistant-message'),
  )
  act(() => {
    renderConversation(1)
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([url]) => url),
    retainedMessage:
      retainedMessage === container.querySelector('.chat-assistant-message'),
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/messages?from=8',
      '/api/sessions/sample-session/actions',
    ],
    retainedMessage: true,
    messages: [
      'Loaded message one.',
      'Loaded message two updated.',
      'New message.',
    ],
  })
})

it('reuses a cached conversation across an A to B to A session switch', async () => {
  const firstSession = { ...session, id: 'cache-session-a', title: 'Session A' }
  const secondSession = {
    ...session,
    id: 'cache-session-b',
    title: 'Session B',
  }
  const firstMessages = Array.from({ length: 21 }, (_, index) => ({
    type: 'assistant' as const,
    text: `A message ${String(index + 1)}`,
  })) satisfies ChatItem[]
  const secondMessages = [
    { type: 'assistant', text: 'B message' },
  ] satisfies ChatItem[]
  const initialFirstResponse = {
    ...messagesResponse(firstMessages, [], { start: 0, total: 21 }),
    stableStart: 0,
    stableEnd: 1,
    stableDigest: 'digest-a',
  }
  const initialSecondResponse = messagesResponse(secondMessages)
  const refreshedFirstMessages = [
    ...firstMessages.slice(1),
    { type: 'assistant', text: 'A message 22' },
  ] satisfies ChatItem[]
  let resolveFirstRefresh!: (response: Response) => void
  const delayedFirstRefresh = new Promise<Response>((resolve) => {
    resolveFirstRefresh = resolve
  })
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/sessions/cache-session-a/messages?limit=100')) {
      return Promise.resolve(jsonResponse(initialFirstResponse))
    }
    if (url.includes('/sessions/cache-session-b/messages?limit=100')) {
      return Promise.resolve(jsonResponse(initialSecondResponse))
    }
    if (
      url.includes(
        '/sessions/cache-session-a/messages?from=0&stableStart=0&stableEnd=1&stableDigest=digest-a',
      )
    ) {
      return delayedFirstRefresh
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/tree')) {
      return Promise.resolve(
        jsonResponse({ revision: 1, sessions: [] satisfies SessionTreeNode[] }),
      )
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes([firstSession, secondSession], firstSession)
  await waitForState(() => container.textContent.includes('A message 1'))
  renderInboxPanes([firstSession, secondSession], secondSession)
  await waitForState(() => container.textContent.includes('B message'))
  renderInboxPanes([firstSession, secondSession], firstSession)
  await waitForState(() =>
    fetcher.mock.calls.some(([input]) =>
      requestUrl(input).includes('&stableDigest=digest-a'),
    ),
  )
  const cachedMessageWasShown = container.textContent.includes('A message 1')
  resolveFirstRefresh(
    jsonResponse(
      messagesResponse(refreshedFirstMessages, [], { start: 1, total: 22 }),
    ),
  )
  await waitForState(() => container.textContent.includes('A message 22'))

  const snapshot = () => ({
    cachedMessageWasShown,
    requests: fetcher.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.includes('/messages') || url.endsWith('/actions')),
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    cachedMessageWasShown: true,
    requests: [
      '/api/sessions/cache-session-a/messages?limit=100',
      '/api/sessions/cache-session-a/actions',
      '/api/sessions/cache-session-b/messages?limit=100',
      '/api/sessions/cache-session-b/actions',
      '/api/sessions/cache-session-a/messages?from=0&stableStart=0&stableEnd=1&stableDigest=digest-a',
      '/api/sessions/cache-session-a/actions',
    ],
    messages: [
      ...firstMessages,
      { type: 'assistant', text: 'A message 22' },
    ].map((message) => message.text),
  })
})

it('shows cached permission actions while the messages refresh is pending', async () => {
  const firstSession = { ...session, id: 'cached-permission-session' }
  const secondSession = { ...session, id: 'next-session' }
  let messagesRequestCount = 0
  let actionsRequestCount = 0
  let resolveMessages: ((response: Response) => void) | undefined
  let resolveActions: ((response: Response) => void) | undefined
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes(`/sessions/${firstSession.id}/messages`)) {
      messagesRequestCount += 1
      if (messagesRequestCount === 1) {
        return Promise.resolve(jsonResponse(messagesResponse([permission])))
      }
      return new Promise<Response>((resolve) => {
        resolveMessages = resolve
      })
    }
    if (url.includes(`/sessions/${secondSession.id}/messages`)) {
      return Promise.resolve(jsonResponse(messagesResponse([])))
    }
    if (url === `/api/sessions/${firstSession.id}/actions`) {
      actionsRequestCount += 1
      if (actionsRequestCount > 1) {
        return new Promise<Response>((resolve) => {
          resolveActions = resolve
        })
      }
      return Promise.resolve(jsonResponse(actions))
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/tree')) {
      return Promise.resolve(jsonResponse({ revision: 1, sessions: [] }))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  renderInboxPanes([firstSession, secondSession], firstSession)
  await waitForState(
    () => container.querySelector('.chat-permission-card') !== null,
  )
  renderInboxPanes([firstSession, secondSession], secondSession)
  await waitForState(() =>
    fetcher.mock.calls.some(([input]) =>
      requestUrl(input).includes(`/sessions/${secondSession.id}/messages`),
    ),
  )
  renderInboxPanes([firstSession, secondSession], firstSession)
  await waitForState(() => resolveActions !== undefined)

  const stateBeforeActions = {
    permissionCard: container.querySelector('.chat-permission-card') !== null,
    composerDisabled: requireElement(
      container.querySelector<HTMLTextAreaElement>('textarea'),
    ).disabled,
    permissionButtons: container.querySelectorAll('.permission-actions button')
      .length,
    messagesPending: resolveMessages !== undefined,
  }
  resolveActions?.(jsonResponse(actions))
  await waitForState(
    () => container.querySelectorAll('.permission-actions button').length === 2,
  )

  const stateAfterActions = {
    composerDisabled: requireElement(
      container.querySelector<HTMLTextAreaElement>('textarea'),
    ).disabled,
    permissionButtons: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.permission-actions button',
      ),
      (button) => ({ label: button.textContent, disabled: button.disabled }),
    ),
    messagesPending: resolveMessages !== undefined,
  }
  await act(async () => {
    resolveMessages?.(jsonResponse(messagesResponse([permission])))
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({ stateBeforeActions, stateAfterActions })
  const expected = {
    stateBeforeActions: {
      permissionCard: true,
      composerDisabled: false,
      permissionButtons: 0,
      messagesPending: true,
    },
    stateAfterActions: {
      composerDisabled: false,
      permissionButtons: [
        { label: 'Approve', disabled: false },
        { label: 'Reject', disabled: false },
      ],
      messagesPending: true,
    },
  }
  expect(snapshot()).toEqual(expected)
})

it('keeps a cleared actions request error from returning after messages load', async () => {
  const failedSession = { ...session, id: 'actions-error-session' }
  let resolveMessages: ((response: Response) => void) | undefined
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return new Promise<Response>((resolve) => {
        resolveMessages = resolve
      })
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(
        jsonResponse({ error: 'Actions unavailable' }, 503),
      )
    }
    if (url.endsWith('/tree')) {
      return Promise.resolve(jsonResponse({ revision: 1, sessions: [] }))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  root ??= createRoot(container)
  act(() => {
    root?.render(
      <SessionConversationCacheProvider>
        <ConversationPane
          session={failedSession}
          sessionTreeRefreshKey={0}
          refreshKey={0}
          onSelectSession={() => undefined}
        />
      </SessionConversationCacheProvider>,
    )
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'Actions unavailable',
  )
  await waitForState(() => resolveMessages !== undefined)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const afterActionsFailure = {
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    composerDisabled: textarea.disabled,
  }
  const pasteEvent = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(pasteEvent, 'clipboardData', {
    value: {
      files: [
        new File(['contents'], 'clipboard.bin', {
          type: 'application/octet-stream',
        }),
      ],
    },
  })
  act(() => {
    void textarea.dispatchEvent(pasteEvent)
  })
  await waitForState(() => container.querySelector('[role="alert"]') === null)
  const afterClear =
    container.querySelector('[role="alert"]')?.textContent ?? null
  await act(async () => {
    resolveMessages?.(jsonResponse(messagesResponse([])))
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    afterActionsFailure,
    afterClear,
    afterMessagesLoad:
      container.querySelector('[role="alert"]')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    afterActionsFailure: {
      alert: 'Actions unavailable',
      composerDisabled: false,
    },
    afterClear: null,
    afterMessagesLoad: null,
  })
})

it('prepends an older page without moving existing messages in the viewport', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const firstVisibleMessage: ChatItem = {
    type: 'assistant',
    text: 'First visible message.',
  }
  const visibleMessages = [
    firstVisibleMessage,
    { type: 'assistant', text: 'Latest visible message.' },
  ] satisfies ChatItem[]
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(visibleMessages, [], { start: 1, total: 3 }),
      ),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'Older message.' }], [], {
          start: 0,
          total: 3,
        }),
      ),
    )
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  mockAssistantMessageLayout(scroll)
  act(() => {
    scroll.scrollTop = 30
    scroll.dispatchEvent(new Event('scroll'))
  })
  const retainedMessage = requireElement(
    container.querySelector('.chat-assistant-message'),
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 3,
  )

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([url]) => url),
    retainedMessage:
      retainedMessage ===
      container.querySelectorAll('.chat-assistant-message')[1],
    scrollTop: scroll.scrollTop,
    olderButton: container.querySelector('.conversation-load-older'),
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/messages?before=1&limit=100',
    ],
    retainedMessage: true,
    scrollTop: 70,
    olderButton: null,
    messages: [
      'Older message.',
      'First visible message.',
      'Latest visible message.',
    ],
  })
})

it('loads older messages from a tail cursor and anchors when the epoch changes', async () => {
  const latestMessage: ChatItem = {
    type: 'assistant',
    text: 'Latest fixture message.',
  }
  const earlierMessage: ChatItem = {
    type: 'assistant',
    text: 'Earlier fixture message.',
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([latestMessage], [], {
            start: 0,
            total: 1,
            epoch: 'fixture-epoch-amber',
            olderCursor: 'fixture-epoch-amber',
          }),
        ),
      )
    }
    if (
      url.endsWith(
        '/messages?olderCursor=fixture-epoch-amber&limit=100&epoch=fixture-epoch-amber',
      )
    ) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([earlierMessage], [], {
            start: 1,
            total: 2,
            epoch: 'fixture-epoch-cobalt',
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 1,
  )
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  mockAssistantMessageLayout(scroll)
  scrollToPosition(scroll, 12)
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )

  const snapshot = () => ({
    messageRequests: fetcher.mock.calls
      .map(([url]) => requestUrl(url))
      .filter((url) => url.includes('/messages?')),
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
    scrollTop: scroll.scrollTop,
    olderButton: container.querySelector('.conversation-load-older'),
  })
  expect(snapshot()).toEqual({
    messageRequests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?olderCursor=fixture-epoch-amber&limit=100&epoch=fixture-epoch-amber',
    ],
    messages: ['Earlier fixture message.', 'Latest fixture message.'],
    scrollTop: 52,
    olderButton: null,
  })
})

it('shows a merge result older than the loaded messages only after their page is loaded', async () => {
  const initialMessages: ChatItem[] = [
    {
      type: 'assistant',
      text: 'First visible message.',
      timestamp: '2099-01-01T00:00:00Z',
    },
    {
      type: 'assistant',
      text: 'Latest visible message.',
      timestamp: '2099-01-01T00:00:01Z',
    },
  ]
  const olderMessage: ChatItem = {
    type: 'assistant',
    text: 'Older message.',
    timestamp: '2000-01-01T00:00:00Z',
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(initialMessages, [], {
            start: 1,
            total: 3,
            epoch: 'fixture-epoch-amber',
            olderCursor: 'fixture-older-page',
          }),
        ),
      )
    }
    if (
      url.endsWith(
        '/messages?before=1&limit=100&epoch=fixture-epoch-amber&olderCursor=fixture-older-page',
      )
    ) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([olderMessage], [], {
            start: 0,
            total: 3,
            epoch: 'fixture-epoch-amber',
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function MergeResultStarter() {
    const feedback = useOptionalAsyncActionFeedback()
    return (
      <>
        <button
          type="button"
          onClick={() => {
            feedback?.start({
              kind: 'merge',
              sessionId: session.id,
              sessionTitle: session.title,
              pullRequestNumber: 9061,
              run: () => Promise.resolve({ status: 'merged' as const }),
            })
          }}
        >
          Start merge action
        </button>
        <output data-merge-status={feedback?.actions[0]?.status ?? ''} />
      </>
    )
  }

  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <MergeResultStarter />
        <ConversationPane
          session={session}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={0}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </AsyncActionFeedbackProvider>,
    )
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  await act(async () => {
    await userEvent.click(
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('button')].find(
          (button) => button.textContent === 'Start merge action',
        ) ?? null,
      ),
    )
  })
  await waitForState(
    () => container.querySelector('[data-merge-status="merged"]') !== null,
  )
  const timeline = () =>
    Array.from(
      container.querySelectorAll(
        '.conversation-scroll .chat-assistant-message, .conversation-scroll .async-action-item--line',
      ),
      (element) => normalizeAsyncActionLineTime(element.textContent),
    )
  const beforeOlderPage = timeline()
  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>('.conversation-load-older'),
      ),
    )
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 3,
  )

  const snapshot = () => ({
    beforeOlderPage,
    afterOlderPage: timeline(),
  })
  expect(snapshot()).toEqual({
    beforeOlderPage: ['First visible message.', 'Latest visible message.'],
    afterOlderPage: [
      'Older message.',
      'Merged PR #9061 · <time>',
      'First visible message.',
      'Latest visible message.',
    ],
  })
})

it('keeps results between the same messages after an epoch reset renumbers them', async () => {
  const initialMessages: ChatItem[] = [
    {
      type: 'assistant',
      text: 'First visible message.',
      timestamp: '2000-01-01T00:00:00Z',
    },
    {
      type: 'assistant',
      text: 'Latest visible message.',
      timestamp: '2000-01-01T00:00:01Z',
    },
  ]
  const laterMessage: ChatItem = {
    type: 'assistant',
    text: 'Later message.',
    timestamp: '2099-01-01T00:00:00+00:00',
  }
  let refreshKey = 0
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(initialMessages, [], {
            start: 40,
            total: 42,
            epoch: 'fixture-epoch-amber',
          }),
        ),
      )
    }
    if (url.includes('/messages?from=')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([...initialMessages, laterMessage], [], {
            start: 0,
            total: 3,
            epoch: 'fixture-epoch-cobalt',
            epochReset: true,
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) {
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)

  function ResultStarter() {
    const feedback = useOptionalAsyncActionFeedback()
    return (
      <button
        type="button"
        onClick={() => {
          feedback?.start({
            kind: 'close',
            sessionId: session.id,
            sessionTitle: session.title,
            run: () => Promise.resolve({ status: 'closed' as const }),
          })
          feedback?.start({
            kind: 'merge',
            sessionId: session.id,
            sessionTitle: session.title,
            pullRequestNumber: 9061,
            run: () => Promise.resolve({ status: 'merged' as const }),
          })
        }}
      >
        Start results
      </button>
    )
  }

  root = createRoot(container)
  const renderConversation = () => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <ResultStarter />
        <ConversationPane
          session={session}
          shouldSkipSessionTreeFetch
          initialSessionTree={[]}
          refreshKey={refreshKey}
          sessionTreeRefreshKey={0}
          onSelectSession={() => undefined}
        />
      </AsyncActionFeedbackProvider>,
    )
  }
  act(renderConversation)
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  await act(async () => {
    await userEvent.click(
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('button')].find(
          (button) => button.textContent === 'Start results',
        ) ?? null,
      ),
    )
  })
  refreshKey = 1
  act(renderConversation)
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 3,
  )

  const snapshot = () =>
    Array.from(
      container.querySelectorAll(
        '.conversation-scroll .chat-assistant-message, .conversation-scroll .async-action-item--line',
      ),
      (element) => normalizeAsyncActionLineTime(element.textContent),
    )
  expect(snapshot()).toEqual([
    'First visible message.',
    'Latest visible message.',
    'Closed session · <time>',
    'Merged PR #9061 · <time>',
    'Later message.',
  ])
})

it('coalesces refresh-key changes while keeping the in-flight response', async () => {
  const messageResponses: Array<(response: Response) => void> = []
  let refreshKey = 0
  let actionsRequestCount = 0
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      return new Promise<Response>((resolve) => {
        messageResponses.push(resolve)
      })
    }
    if (url.endsWith('/actions')) {
      actionsRequestCount += 1
      return Promise.resolve(jsonResponse(actions))
    }
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderConversation = () => {
    root?.render(
      <ConversationPane
        session={session}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  }
  const visibleMessages = () =>
    Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    )

  act(renderConversation)
  await waitForState(() => messageResponses.length === 1)
  refreshKey = 1
  act(renderConversation)
  refreshKey = 2
  act(renderConversation)
  const requestsBeforeResponse = messageResponses.length
  const actionsRequestsBeforeResponse = actionsRequestCount
  const resolveFirstResponse = messageResponses[0]
  if (resolveFirstResponse === undefined)
    throw new Error('Expected the initial message response')
  await act(async () => {
    resolveFirstResponse(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'Initial message.' }], []),
      ),
    )
    await Promise.resolve()
  })
  await waitForState(() => messageResponses.length === 2)

  const snapshot = () => ({
    requestUrls: fetcher.mock.calls
      .map(([url]) => requestUrl(url))
      .filter((url) => url.includes('/messages?')),
    requestsBeforeResponse,
    requestsAfterResponse: messageResponses.length,
    actionsRequestsBeforeResponse,
    actionsRequestCount,
    visibleMessages: visibleMessages(),
    loadingStatus:
      container.querySelector('.conversation-status')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    requestUrls: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?from=0',
    ],
    requestsBeforeResponse: 1,
    requestsAfterResponse: 2,
    actionsRequestsBeforeResponse: 3,
    actionsRequestCount: 4,
    visibleMessages: ['Initial message.'],
    loadingStatus: null,
  })
})

it('releases resend after its queued refresh while polling queues another', async () => {
  const messageResponses: Array<(response: Response) => void> = []
  let pendingMessageRequestCount = 0
  let requestPollingRefresh: (() => void) | undefined
  const undeliveredMessage: ChatItem = {
    type: 'queued_user',
    content: [{ type: 'text', text: 'Retry the fixture operation.' }],
    queuedPromptId: 'fixture-undelivered-prompt',
    undelivered: true,
  }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      pendingMessageRequestCount += 1
      return new Promise<Response>((resolve) => {
        messageResponses.push((response) => {
          pendingMessageRequestCount -= 1
          resolve(response)
        })
      })
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    if (url.endsWith('/queued-prompts/fixture-undelivered-prompt/resend')) {
      return Promise.resolve(
        jsonResponse({
          ok: true,
          queuedPromptId: 'fixture-replacement-prompt',
        }),
      )
    }
    return Promise.resolve(jsonResponse({}))
  })
  const resolveMessages = (index: number) => {
    const resolve = messageResponses[index]
    if (resolve === undefined) {
      throw new Error('Expected a pending message request')
    }
    resolve(jsonResponse(messagesResponse([undeliveredMessage])))
  }
  const triggerPollingRefresh = () => {
    if (requestPollingRefresh === undefined) {
      throw new Error('Expected the conversation refresh callback')
    }
    requestPollingRefresh()
  }
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)

  function RecoveryHarness() {
    const [refreshKey, setRefreshKey] = useState(0)
    requestPollingRefresh = () => {
      setRefreshKey((current) => current + 1)
    }
    return (
      <AsyncActionFeedbackProvider>
        <SessionOperationProvider>
          <ConversationPane
            session={session}
            shouldSkipSessionTreeFetch
            initialSessionTree={[]}
            refreshKey={refreshKey}
            sessionTreeRefreshKey={0}
            onSelectSession={() => undefined}
          />
        </SessionOperationProvider>
      </AsyncActionFeedbackProvider>
    )
  }

  act(() => root?.render(<RecoveryHarness />))
  await waitForState(() => messageResponses.length === 1)
  await act(async () => {
    resolveMessages(0)
    await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('.chat-undelivered-primary')?.textContent ===
      'Resend',
  )
  act(() => {
    triggerPollingRefresh()
  })
  await waitForState(() => messageResponses.length === 2)
  await userEvent.click(
    requireElement(
      container.querySelector<HTMLButtonElement>('.chat-undelivered-primary'),
    ),
  )
  await waitForState(() =>
    fetcher.mock.calls.some(([input]) =>
      requestUrl(input).endsWith(
        '/queued-prompts/fixture-undelivered-prompt/resend',
      ),
    ),
  )
  await waitForState(
    () => container.querySelector('.chat-undelivered-primary') === null,
  )

  await act(async () => {
    resolveMessages(1)
    await Promise.resolve()
  })
  await waitForState(() => messageResponses.length === 3)
  act(() => {
    triggerPollingRefresh()
  })
  await act(async () => {
    resolveMessages(2)
    await Promise.resolve()
  })
  await waitForState(() => messageResponses.length === 4)
  await waitForState(
    () =>
      container.querySelector('.chat-undelivered-primary')?.textContent ===
      'Resend',
  )

  const snapshot = () => ({
    messageRequestCount: messageResponses.length,
    pendingMessageRequestCount,
    resendButtonText:
      container.querySelector<HTMLButtonElement>('.chat-undelivered-primary')
        ?.textContent ?? null,
    resendButtonDisabled:
      container.querySelector<HTMLButtonElement>('.chat-undelivered-primary')
        ?.disabled ?? null,
  })
  expect(snapshot()).toEqual({
    messageRequestCount: 4,
    pendingMessageRequestCount: 1,
    resendButtonText: 'Resend',
    resendButtonDisabled: false,
  })
  await act(async () => {
    resolveMessages(3)
    await Promise.resolve()
  })
})

it('discards a message response after switching away and back to its session', async () => {
  const messageResponses: Array<(response: Response) => void> = []
  let selectedSession = session
  const otherSession = { ...session, id: 'other-session' }
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('/messages?')) {
      return new Promise<Response>((resolve) => {
        messageResponses.push(resolve)
      })
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderConversation = () => {
    root?.render(
      <ConversationPane
        session={selectedSession}
        shouldSkipSessionTreeFetch
        initialSessionTree={[]}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  }
  const resolveMessageResponse = async (index: number, text: string) => {
    const resolve = messageResponses[index]
    if (resolve === undefined) throw new Error('Expected a message response')
    await act(async () => {
      resolve(jsonResponse(messagesResponse([{ type: 'assistant', text }], [])))
      await Promise.resolve()
    })
  }
  const visibleMessages = () =>
    Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    )

  act(renderConversation)
  await waitForState(() => messageResponses.length === 1)
  selectedSession = otherSession
  act(renderConversation)
  selectedSession = session
  act(renderConversation)
  await resolveMessageResponse(0, 'Previous visit message.')
  await waitForState(() => messageResponses.length === 2)
  const afterPreviousVisitResponse = visibleMessages()
  await resolveMessageResponse(1, 'Current session message.')
  await waitForState(() => visibleMessages()[0] === 'Current session message.')

  const snapshot = () => ({
    requestUrls: fetcher.mock.calls
      .map(([url]) => requestUrl(url))
      .filter((url) => url.includes('/messages?')),
    afterPreviousVisitResponse,
    visibleMessages: visibleMessages(),
  })
  expect(snapshot()).toEqual({
    requestUrls: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?limit=100',
    ],
    afterPreviousVisitResponse: [],
    visibleMessages: ['Current session message.'],
  })
})

it('keeps the current page when older history ends and clears its scroll anchor', async () => {
  const resetMessages: ChatItem[] = [
    { type: 'assistant', text: 'Reset fixture response.' },
    { type: 'assistant', text: 'Current fixture response.' },
  ]
  let refreshKey = 0
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([question], [], {
            start: 0,
            total: 1,
            epoch: 'fixture-epoch-amber',
            olderCursor: 'fixture-epoch-amber',
            activeQuestionIndex: 0,
          }),
        ),
      )
    }
    if (
      url.endsWith(
        '/messages?olderCursor=fixture-epoch-amber&limit=100&epoch=fixture-epoch-amber',
      )
    ) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([], [], {
            start: 0,
            total: 1,
            epoch: 'fixture-epoch-amber',
            activeQuestionIndex: null,
          }),
        ),
      )
    }
    if (url.endsWith('/messages?from=0&epoch=fixture-epoch-amber')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(resetMessages, [], {
            start: 0,
            total: 2,
            epoch: 'fixture-epoch-cobalt',
            epochReset: true,
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderConversation = () => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  }
  act(renderConversation)
  await waitForState(
    () => container.querySelectorAll('.chat-question-card').length === 1,
  )
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  Object.defineProperties(scroll, {
    scrollHeight: {
      configurable: true,
      get: () =>
        100 +
        (container.querySelectorAll('.chat-question-card').length +
          container.querySelectorAll('.chat-assistant-message').length) *
          40,
    },
    clientHeight: { configurable: true, value: 100 },
    scrollTop: { configurable: true, writable: true, value: 0 },
  })
  act(() => {
    scroll.scrollTop = 10
    scroll.dispatchEvent(new Event('scroll'))
  })
  await waitForState(
    () => container.querySelector('.conversation-load-older') === null,
  )

  refreshKey = 1
  act(renderConversation)
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )

  const snapshot = () => ({
    messageRequests: fetcher.mock.calls
      .map(([url]) => requestUrl(url))
      .filter((url) => url.includes('/messages?')),
    questionCards: container.querySelectorAll('.chat-question-card').length,
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
    scrollTop: scroll.scrollTop,
    olderButton: container.querySelector('.conversation-load-older'),
  })
  expect(snapshot()).toEqual({
    messageRequests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?olderCursor=fixture-epoch-amber&limit=100&epoch=fixture-epoch-amber',
      '/api/sessions/sample-session/messages?from=0&epoch=fixture-epoch-amber',
    ],
    questionCards: 0,
    messages: ['Reset fixture response.', 'Current fixture response.'],
    // "Start of session" takes the place of the button and is 1px shorter.
    scrollTop: 9,
    olderButton: null,
  })
})

it('replaces loaded messages when an older cursor resets the epoch', async () => {
  const currentMessage: ChatItem = {
    type: 'assistant',
    text: 'Current fixture response.',
  }
  const resetMessages: ChatItem[] = [
    { type: 'assistant', text: 'Reset fixture response.' },
  ]
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse([currentMessage], [], {
            start: 0,
            total: 1,
            epoch: 'fixture-epoch-amber',
            olderCursor: 'fixture-epoch-amber',
          }),
        ),
      )
    }
    if (
      url.endsWith(
        '/messages?olderCursor=fixture-epoch-amber&limit=100&epoch=fixture-epoch-amber',
      )
    ) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(resetMessages, [], {
            start: 0,
            total: 1,
            epoch: 'fixture-epoch-cobalt',
            epochReset: true,
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 1,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  await waitForState(() =>
    container.textContent.includes('Reset fixture response.'),
  )

  const snapshot = () => ({
    messageRequests: fetcher.mock.calls
      .map(([url]) => requestUrl(url))
      .filter((url) => url.includes('/messages?')),
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
    olderButton: container.querySelector('.conversation-load-older'),
  })
  expect(snapshot()).toEqual({
    messageRequests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?olderCursor=fixture-epoch-amber&limit=100&epoch=fixture-epoch-amber',
    ],
    messages: ['Reset fixture response.'],
    olderButton: null,
  })
})

it('keeps an epoch refresh prefix and replaces it after the epoch changes', async () => {
  const initialMessages: ChatItem[] = [
    { type: 'assistant', text: 'Earlier fixture message.' },
    { type: 'assistant', text: 'Latest fixture message.' },
  ]
  const stableEpochMessages: ChatItem[] = [
    { type: 'assistant', text: 'Newer fixture message.' },
    { type: 'assistant', text: 'Newest fixture message.' },
  ]
  const changedEpochMessages: ChatItem[] = [
    { type: 'assistant', text: 'Reset fixture message.' },
    { type: 'assistant', text: 'Current fixture message.' },
  ]
  let refreshCount = 0
  let refreshKey = 0
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(initialMessages, [], {
            start: 1,
            total: 3,
            epoch: 'fixture-epoch-amber',
            olderCursor: 'fixture-epoch-amber',
            stableStart: 1,
            stableEnd: 2,
            stableDigest: 'fixture-digest-cyan',
          }),
        ),
      )
    }
    if (url.includes('/messages?from=')) {
      refreshCount += 1
      return Promise.resolve(
        jsonResponse(
          refreshCount === 1
            ? messagesResponse(stableEpochMessages, [], {
                start: 2,
                total: 4,
                epoch: 'fixture-epoch-amber',
                olderCursor: 'fixture-epoch-amber',
              })
            : messagesResponse(changedEpochMessages, [], {
                start: 0,
                total: 2,
                epoch: 'fixture-epoch-cobalt',
              }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(jsonResponse({}))
  })
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  const renderConversation = () => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  }
  act(renderConversation)
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  refreshKey = 1
  act(renderConversation)
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 3,
  )
  const stableEpochMessagesOnScreen = Array.from(
    container.querySelectorAll('.chat-assistant-message'),
    (element) => element.textContent,
  )
  refreshKey = 2
  act(renderConversation)
  await waitForState(
    () =>
      container.querySelectorAll('.chat-assistant-message').length === 2 &&
      container.textContent.includes('Current fixture message.'),
  )

  const snapshot = () => ({
    messageRequests: fetcher.mock.calls
      .map(([url]) => requestUrl(url))
      .filter((url) => url.includes('/messages?')),
    stableEpochMessagesOnScreen,
    changedEpochMessagesOnScreen: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    messageRequests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/messages?from=1&epoch=fixture-epoch-amber&olderCursor=fixture-epoch-amber&stableStart=1&stableEnd=2&stableDigest=fixture-digest-cyan',
      '/api/sessions/sample-session/messages?from=1&epoch=fixture-epoch-amber&olderCursor=fixture-epoch-amber',
    ],
    stableEpochMessagesOnScreen: [
      'Earlier fixture message.',
      'Newer fixture message.',
      'Newest fixture message.',
    ],
    changedEpochMessagesOnScreen: [
      'Reset fixture message.',
      'Current fixture message.',
    ],
  })
})

it('loads an older page near the top and ignores repeated scrolls while it loads', async () => {
  const visibleMessages = [
    { type: 'assistant', text: 'First visible message.' },
    { type: 'assistant', text: 'Latest visible message.' },
  ] satisfies ChatItem[]
  let resolveOlderPage: ((response: Response) => void) | undefined
  const olderPage = new Promise<Response>((resolve) => {
    resolveOlderPage = resolve
  })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(visibleMessages, [], { start: 1, total: 3 }),
      ),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
    .mockReturnValueOnce(olderPage)
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  Object.defineProperties(scroll, {
    scrollHeight: {
      configurable: true,
      get: () =>
        100 + container.querySelectorAll('.chat-assistant-message').length * 40,
    },
    clientHeight: { configurable: true, value: 100 },
    scrollTop: { configurable: true, writable: true, value: 0 },
  })
  act(() => {
    scroll.scrollTop = 30
    scroll.dispatchEvent(new Event('scroll'))
    scroll.dispatchEvent(new Event('scroll'))
  })
  act(() => {
    scroll.scrollTop = 80
    scroll.dispatchEvent(new Event('scroll'))
  })
  await waitForState(() => fetcher.mock.calls.length === 3)
  const loadingState = {
    requests: fetcher.mock.calls.map(([url]) => requestUrl(url)),
    loadingLabel: container.querySelector('.conversation-load-older')
      ?.textContent,
  }
  await act(async () => {
    resolveOlderPage?.(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'Older message.' }], [], {
          start: 0,
          total: 3,
        }),
      ),
    )
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const anchoredScrollTop = scroll.scrollTop
  act(() => {
    scroll.scrollTop = 0
    scroll.dispatchEvent(new Event('scroll'))
  })

  const snapshot = () => ({
    loadingState,
    scrollTop: anchoredScrollTop,
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
    olderButton: container.querySelector('.conversation-load-older'),
  })
  expect(snapshot()).toEqual({
    loadingState: {
      requests: [
        '/api/sessions/sample-session/messages?limit=100',
        '/api/sessions/sample-session/actions',
        '/api/sessions/sample-session/messages?before=1&limit=100',
      ],
      loadingLabel: 'Loading older messages…',
    },
    scrollTop: 120,
    messages: [
      'Older message.',
      'First visible message.',
      'Latest visible message.',
    ],
    olderButton: null,
  })
})

it('prunes to the latest 200 messages at the bottom and can load the discarded range again', async () => {
  const assistantMessage = (index: number): ChatItem => ({
    type: 'assistant',
    text: `Message ${String(index)}.`,
  })
  const firstPage = Array.from({ length: 100 }, (_, index) =>
    assistantMessage(index + 200),
  )
  const secondPage = Array.from({ length: 100 }, (_, index) =>
    assistantMessage(index + 100),
  )
  const thirdPage = Array.from({ length: 100 }, (_, index) =>
    assistantMessage(index),
  )
  const refreshedMessages = Array.from({ length: 301 }, (_, index) =>
    assistantMessage(index),
  )
  refreshedMessages[150] = proposal
  refreshedMessages[300] = question
  const refetchedOlderMessages = Array.from({ length: 100 }, (_, index) =>
    assistantMessage(index + 1),
  )
  const conversationMessageCount = () =>
    container.querySelectorAll(
      '.chat-assistant-message, .chat-question-card, .chat-proposal-card',
    ).length
  let refreshKey = 0
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('before=200')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(secondPage, [], { start: 100, total: 300 }),
        ),
      )
    }
    if (url.includes('before=100')) {
      return Promise.resolve(
        jsonResponse(messagesResponse(thirdPage, [], { start: 0, total: 300 })),
      )
    }
    if (url.includes('before=101')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(refetchedOlderMessages, [], {
            start: 1,
            total: 301,
          }),
        ),
      )
    }
    if (url.includes('from=0')) {
      return Promise.resolve(
        jsonResponse(
          messagesResponse(refreshedMessages, [], {
            start: 0,
            total: 301,
            hasUnansweredProposal: true,
            activeQuestionIndex: 300,
          }),
        ),
      )
    }
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(
      jsonResponse(messagesResponse(firstPage, [], { start: 200, total: 300 })),
    )
  })
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  const renderConversation = () => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen
      />,
    )
  }
  act(renderConversation)
  await waitForState(() => conversationMessageCount() === 100)
  const scroll = requireElement(
    container.querySelector<HTMLDivElement>('.conversation-scroll'),
  )
  Object.defineProperties(scroll, {
    scrollHeight: {
      configurable: true,
      get: () =>
        100 +
        container.querySelectorAll(
          '.chat-assistant-message, .chat-question-card, .chat-proposal-card',
        ).length *
          10,
    },
    clientHeight: { configurable: true, value: 100 },
    scrollTop: { configurable: true, writable: true, value: 0 },
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  await waitForState(() => conversationMessageCount() === 200)
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  await waitForState(() => conversationMessageCount() === 300)
  const retainedMessage = requireElement(
    Array.from(container.querySelectorAll('.chat-assistant-message')).find(
      (element) => element.textContent === 'Message 101.',
    ) ?? null,
  )
  refreshKey += 1
  act(renderConversation)
  await waitForState(() => conversationMessageCount() === 200)
  const retainedMessageReused =
    retainedMessage === container.querySelector('.chat-assistant-message')
  const prunedState = {
    startOfMessages: container.querySelector('.chat-assistant-message')
      ?.textContent,
    endOfMessages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
    ).at(-1)?.textContent,
    questionChoicesDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button',
      ),
      (button) => button.disabled,
    ),
    composerPlaceholder: container
      .querySelector<HTMLTextAreaElement>(
        'form.conversation-composer:not(.chat-question-composer) textarea',
      )
      ?.getAttribute('placeholder'),
  }
  act(() => {
    scroll.scrollTop = 0
    scroll.dispatchEvent(new Event('scroll'))
  })
  await waitForState(() => conversationMessageCount() === 300)

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([url]) => requestUrl(url)),
    loadedMessageCount: conversationMessageCount(),
    prunedState,
    reloadedFirstMessage: container.querySelector('.chat-assistant-message')
      ?.textContent,
    retainedMessageReused,
    olderButton: container.querySelector('.conversation-load-older') !== null,
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/messages?before=200&limit=100',
      '/api/sessions/sample-session/messages?before=100&limit=100',
      '/api/sessions/sample-session/messages?from=0',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/messages?before=101&limit=100',
    ],
    loadedMessageCount: 300,
    prunedState: {
      startOfMessages: 'Message 101.',
      endOfMessages: 'Message 299.',
      questionChoicesDisabled: [false, false],
      composerPlaceholder: 'Message session',
    },
    reloadedFirstMessage: 'Message 1.',
    retainedMessageReused: true,
    olderButton: true,
  })
}, 60_000)

it('re-enables older-page loading after a request fails so it can be retried', async () => {
  const jsonResponse = (body: unknown, status = 200) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    })
  const visibleMessages = [
    { type: 'assistant', text: 'First visible message.' },
    { type: 'assistant', text: 'Latest visible message.' },
  ] satisfies ChatItem[]
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse(visibleMessages, [], { start: 1, total: 3 }),
      ),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
    .mockResolvedValueOnce(
      jsonResponse({ error: 'Older messages unavailable' }, 503),
    )
    .mockResolvedValueOnce(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'Older message.' }], [], {
          start: 0,
          total: 3,
        }),
      ),
    )
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  const olderButton = requireElement(
    container.querySelector<HTMLButtonElement>('.conversation-load-older'),
  )
  act(() => {
    olderButton.click()
  })
  await waitForState(
    () =>
      container.querySelector('[role="alert"]')?.textContent ===
      'Older messages unavailable',
  )
  const stateAfterFailure = {
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
    error: container.querySelector('[role="alert"]')?.textContent,
    buttonDisabled: olderButton.disabled,
  }
  act(() => {
    olderButton.click()
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 3,
  )

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([url]) => url),
    stateAfterFailure,
    finalState: {
      messages: Array.from(
        container.querySelectorAll('.chat-assistant-message'),
        (element) => element.textContent,
      ),
      error: container.querySelector('[role="alert"]')?.textContent ?? null,
      olderButton: container.querySelector('.conversation-load-older'),
    },
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/messages?before=1&limit=100',
      '/api/sessions/sample-session/messages?before=1&limit=100',
    ],
    stateAfterFailure: {
      messages: ['First visible message.', 'Latest visible message.'],
      error: 'Older messages unavailable',
      buttonDisabled: false,
    },
    finalState: {
      messages: [
        'Older message.',
        'First visible message.',
        'Latest visible message.',
      ],
      error: null,
      olderButton: null,
    },
  })
})

it('keeps an older page loaded when a conversation refresh overlaps its request', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const firstVisibleMessage: ChatItem = {
    type: 'assistant',
    text: 'First visible message.',
  }
  const visibleMessages = [
    firstVisibleMessage,
    { type: 'assistant', text: 'Latest visible message.' },
  ] satisfies ChatItem[]
  let resolveOlderPage: ((response: Response) => void) | undefined
  let resolveRefresh: ((response: Response) => void) | undefined
  const olderPage = new Promise<Response>((resolve) => {
    resolveOlderPage = resolve
  })
  const refreshPage = new Promise<Response>((resolve) => {
    resolveRefresh = resolve
  })
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('before=')) return olderPage
    if (url.includes('from=')) return refreshPage
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(
      jsonResponse(
        messagesResponse(visibleMessages, [], { start: 1, total: 3 }),
      ),
    )
  })
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  const renderConversation = (refreshKey: number) => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  }
  act(() => {
    renderConversation(0)
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
  })
  act(() => {
    renderConversation(1)
  })
  await waitForState(() =>
    fetcher.mock.calls.some(([url]) => requestUrl(url).includes('from=')),
  )
  await act(async () => {
    resolveOlderPage?.(
      jsonResponse(
        messagesResponse([{ type: 'assistant', text: 'Older message.' }], [], {
          start: 0,
          total: 3,
        }),
      ),
    )
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 3,
  )
  await act(async () => {
    resolveRefresh?.(
      jsonResponse(
        messagesResponse(
          [
            firstVisibleMessage,
            { type: 'assistant', text: 'Latest visible message updated.' },
            { type: 'assistant', text: 'New message.' },
          ],
          [],
          { start: 1, total: 4 },
        ),
      ),
    )
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([url]) => requestUrl(url)),
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
    olderButton: container.querySelector('.conversation-load-older'),
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/messages?before=1&limit=100',
      '/api/sessions/sample-session/messages?from=1',
      '/api/sessions/sample-session/actions',
    ],
    messages: [
      'Older message.',
      'First visible message.',
      'Latest visible message updated.',
      'New message.',
    ],
    olderButton: null,
  })
})

it('discards an older page after a refresh changes the conversation epoch', async () => {
  const originalMessages: ChatItem[] = [
    { type: 'assistant', text: 'Original first message.' },
    { type: 'assistant', text: 'Original latest message.' },
  ]
  const refreshedMessages: ChatItem[] = [
    { type: 'assistant', text: 'Replacement first message.' },
    { type: 'assistant', text: 'Replacement latest message.' },
  ]
  let resolveOlderPage: ((response: Response) => void) | undefined
  let resolveRefresh: ((response: Response) => void) | undefined
  const olderPage = new Promise<Response>((resolve) => {
    resolveOlderPage = resolve
  })
  const refreshPage = new Promise<Response>((resolve) => {
    resolveRefresh = resolve
  })
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.includes('from=')) return refreshPage
    if (url.includes('olderCursor=')) return olderPage
    if (url.endsWith('/actions')) return Promise.resolve(jsonResponse(actions))
    return Promise.resolve(
      jsonResponse(
        messagesResponse(originalMessages, [], {
          start: 0,
          total: 2,
          epoch: 'fixture-epoch-original',
          olderCursor: 'fixture-epoch-original',
        }),
      ),
    )
  })
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  const renderConversation = (refreshKey: number) => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={refreshKey}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  }
  act(() => {
    renderConversation(0)
  })
  await waitForState(
    () => container.querySelectorAll('.chat-assistant-message').length === 2,
  )
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-load-older')
      ?.click()
    renderConversation(1)
  })
  await waitForState(() =>
    fetcher.mock.calls.some(([url]) => requestUrl(url).includes('from=')),
  )
  await act(async () => {
    resolveRefresh?.(
      jsonResponse(
        messagesResponse(refreshedMessages, [], {
          start: 0,
          total: 2,
          epoch: 'fixture-epoch-replacement',
          olderCursor: 'fixture-epoch-replacement',
          epochReset: true,
        }),
      ),
    )
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('.chat-assistant-message')?.textContent ===
      'Replacement first message.',
  )
  await act(async () => {
    resolveOlderPage?.(
      jsonResponse(
        messagesResponse(
          [{ type: 'assistant', text: 'Stale older message.' }],
          [],
          {
            start: 0,
            total: 3,
            epoch: 'fixture-epoch-stale',
            olderCursor: 'fixture-epoch-stale',
          },
        ),
      ),
    )
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([url]) => requestUrl(url)),
    messages: Array.from(
      container.querySelectorAll('.chat-assistant-message'),
      (element) => element.textContent,
    ),
    olderButton: container.querySelector<HTMLButtonElement>(
      '.conversation-load-older',
    )
      ? {
          text: container.querySelector('.conversation-load-older')
            ?.textContent,
          disabled: container.querySelector<HTMLButtonElement>(
            '.conversation-load-older',
          )?.disabled,
        }
      : null,
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
      '/api/sessions/sample-session/messages?olderCursor=fixture-epoch-original&limit=100&epoch=fixture-epoch-original',
      '/api/sessions/sample-session/messages?from=0&epoch=fixture-epoch-original&olderCursor=fixture-epoch-original',
      '/api/sessions/sample-session/actions',
    ],
    messages: ['Replacement first message.', 'Replacement latest message.'],
    olderButton: { text: 'Load older messages', disabled: false },
  })
})

it('uses full conversation metadata for questions and proposals', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const firstQuestion: ChatItem = {
    ...question,
    questions: [
      {
        ...questionPrompt,
        question: 'The active question from the loaded page?',
      },
    ],
  }
  const laterQuestion: ChatItem = {
    ...question,
    questions: [
      {
        ...questionPrompt,
        question: 'A later, already answered question?',
        answer: 'Window B',
      },
    ],
  }
  const page = messagesResponse([firstQuestion, laterQuestion], [], {
    start: 10,
    total: 20,
    hasUnansweredProposal: true,
    activeQuestionIndex: 10,
  })
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(jsonResponse(page))
    .mockResolvedValueOnce(jsonResponse(actions))
  stubFetchBesideOwnMessages(fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
        sessionInfoOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelectorAll('.chat-question-choices button').length === 4,
  )

  const snapshot = () => ({
    request: fetcher.mock.calls.map(([url]) => url),
    questionChoicesDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-question-choices button',
      ),
      (button) => button.disabled,
    ),
    composerPlaceholder: container
      .querySelector<HTMLTextAreaElement>(
        'form.conversation-composer:not(.chat-question-composer) textarea',
      )
      ?.getAttribute('placeholder'),
  })
  expect(snapshot()).toEqual({
    request: [
      '/api/sessions/sample-session/messages?limit=100',
      '/api/sessions/sample-session/actions',
    ],
    questionChoicesDisabled: [false, false, true, true],
    composerPlaceholder: 'Message session',
  })
})

it('skips committing an unchanged memoized conversation row', () => {
  const message: ChatItem = {
    type: 'assistant',
    text: 'The conversation is unchanged.',
  }
  const sessions: Session[] = []
  const onAction = () => Promise.resolve(true)
  const onOpenInTerminal = () => undefined
  const onSelectSession = () => undefined
  const renderMessage = vi.mocked(renderConversationMessage)
  renderMessage.mockClear()
  const rowProps = {
    actions,
    actionsReady: true,
    isMobile: false,
    message,
    pendingAction: null,
    openInTerminalStatus: null,
    sessionEngine: 'claude' as const,
    sessions,
    onAction,
    onOpenInTerminal,
    onSelectSession,
  }
  root = createRoot(container)
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} />)
  })
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} />)
  })

  expect(renderMessage).toHaveBeenCalledTimes(1)
})

it('rerenders a user message when rewind becomes available', () => {
  const message: ChatItem = {
    type: 'user',
    text: 'Revisit this request.',
    rewindId: 'fixture-user-message',
  }
  const sessions: Session[] = []
  const onAction = () => Promise.resolve(true)
  const onOpenInTerminal = () => undefined
  const onSelectSession = () => undefined
  const onRewind = () => Promise.resolve(true)
  const renderMessage = vi.mocked(renderConversationMessage)
  renderMessage.mockClear()
  const rowProps = {
    actions,
    actionsReady: true,
    isMobile: false,
    message,
    pendingAction: null,
    openInTerminalStatus: null,
    sessionEngine: 'claude' as const,
    sessions,
    onAction,
    onOpenInTerminal,
    onSelectSession,
    onRewind,
  }
  root = createRoot(container)
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} />)
  })
  act(() => {
    root?.render(
      <ConversationMessageRow
        {...rowProps}
        actions={{ ...actions, rewind: true }}
      />,
    )
  })

  const snapshot = () => ({
    renderCount: renderMessage.mock.calls.length,
    rewindLabel:
      container.querySelector('.chat-rewind-menu summary')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    renderCount: 2,
    rewindLabel: 'Rewind',
  })
})

it('refreshes a memoized message time when the local day changes', () => {
  const timestamp = new Date(2030, 8, 11, 23, 58).toISOString()
  const message: ChatItem = {
    type: 'event',
    kind: 'system',
    text: 'A fictional event occurred.',
    failed: false,
    timestamp,
  }
  const sessions: Session[] = []
  const onAction = () => Promise.resolve(true)
  const onOpenInTerminal = () => undefined
  const onSelectSession = () => undefined
  const renderMessage = vi.mocked(renderConversationMessage)
  renderMessage.mockClear()
  const beforeMidnight = new Date(2030, 8, 11, 23, 59)
  const rowProps = {
    actions,
    actionsReady: true,
    isMobile: false,
    message,
    now: beforeMidnight,
    pendingAction: null,
    openInTerminalStatus: null,
    sessionEngine: 'claude' as const,
    sessions,
    onAction,
    onOpenInTerminal,
    onSelectSession,
  }
  const afterMidnight = new Date(2030, 8, 12, 0, 1)
  root = createRoot(container)
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} />)
  })
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} now={beforeMidnight} />)
  })
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} now={afterMidnight} />)
  })

  const getActual = () => ({
    renderCount: renderMessage.mock.calls.length,
    time: container.querySelector('time')?.textContent ?? null,
  })
  expect(getActual()).toEqual({
    renderCount: 2,
    time: formatMessageTime(timestamp, afterMidnight),
  })
})

it('passes the changed local day through the memoized message elements', () => {
  const timestamp = new Date(2030, 8, 11, 23, 58).toISOString()
  const beforeMidnight = new Date(2030, 8, 11, 23, 59)
  const afterMidnight = new Date(2030, 8, 12, 0, 1)
  const message: ChatItem = {
    type: 'event',
    kind: 'system',
    text: 'A fictional event occurred.',
    failed: false,
    timestamp,
  }
  const messages = [message]
  const sessions: Session[] = []
  const pendingPermissionActions = {}
  const onAction = () => Promise.resolve(true)
  const onSelectSession = () => undefined
  const render = () => {
    root ??= createRoot(container)
    act(() => {
      root?.render(
        <ConversationPaneView
          session={session}
          sessions={sessions}
          messages={messages}
          actions={null}
          pendingPermissionActions={pendingPermissionActions}
          loading={false}
          error={null}
          onAction={onAction}
          onSelectSession={onSelectSession}
        />,
      )
    })
  }
  vi.useFakeTimers()
  try {
    vi.setSystemTime(beforeMidnight)
    render()
    vi.setSystemTime(afterMidnight)
    render()

    const getActual = () => container.querySelector('time')?.textContent ?? null
    expect(getActual()).toBe(formatMessageTime(timestamp, afterMidnight))
  } finally {
    vi.useRealTimers()
  }
})

it('keeps a todo comment when a preceding conversation row arrives', () => {
  const todo: ChatItem = {
    type: 'todo',
    seq: 12,
    title: 'Review the deployment plan',
    detail: null,
    completed: false,
    resolution: null,
    comment: null,
  }
  renderConversationMessages([todo], 0)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  setTextareaValue(textarea, 'Keep the rollback step')

  renderConversationMessages(
    [{ type: 'assistant', text: 'A new reply arrived.' }, todo],
    1,
  )

  expectDraftRetained(textarea, '.chat-todo-comment', 'Keep the rollback step')
})

it('keeps a question answer draft when a preceding conversation row arrives', () => {
  const question: ChatItem = {
    type: 'question',
    requestId: 'question-request-3',
    questions: [
      {
        header: 'Retry behavior',
        question: 'Which behavior should be used?',
        choices: [{ label: 'Retry once' }, { label: 'Do not retry' }],
        multi_select: true,
        answer: null,
      },
    ],
  }
  renderConversationMessages([question], 0)
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>(
      '.chat-question-prompt textarea',
    ),
  )
  setTextareaValue(textarea, 'Use the bounded option')

  renderConversationMessages(
    [{ type: 'assistant', text: 'A new reply arrived.' }, question],
    1,
  )

  expectDraftRetained(
    textarea,
    '.chat-question-prompt textarea',
    'Use the bounded option',
  )
})

it.each([
  {
    cardType: 'proposal',
    atBottom: false,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'proposal',
    atBottom: true,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: false,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: true,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: false,
    nearBottom: false,
    resolution: 'rejected',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: true,
    nearBottom: false,
    resolution: 'rejected',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: false,
    nearBottom: false,
    resolution: 'withdrawn',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'proposal',
    atBottom: true,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 63,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: true,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 63,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: true,
    nearBottom: false,
    resolution: 'rejected',
    resolvedSeq: 63,
    cleanupTrigger: 'response',
  },
  {
    cardType: 'todo',
    atBottom: false,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 62,
    cleanupTrigger: 'scroll',
  },
  {
    cardType: 'todo',
    atBottom: false,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
    viewportHeight: 560,
    requiresOffscreenCleanup: true,
  },
  {
    cardType: 'todo',
    atBottom: true,
    nearBottom: false,
    resolution: 'completed',
    resolvedSeq: 63,
    cleanupTrigger: 'scroll',
    resolutionScrollDistance: 10,
    requiresBottomPaddingCleanup: true,
  },
  {
    cardType: 'todo',
    atBottom: false,
    nearBottom: true,
    resolution: 'completed',
    resolvedSeq: 62,
    cleanupTrigger: 'response',
  },
] as const)(
  'keeps the remaining $cardType cards in place when resolving card $resolvedSeq as $resolution atBottom=$atBottom nearBottom=$nearBottom cleanup=$cleanupTrigger viewportHeight=$viewportHeight',
  ({
    cardType,
    atBottom,
    nearBottom,
    resolution,
    resolvedSeq,
    cleanupTrigger,
    viewportHeight,
    resolutionScrollDistance: requestedResolutionScrollDistance,
    requiresOffscreenCleanup,
    requiresBottomPaddingCleanup,
  }) => {
    container.style.cssText = 'width: 900px; height: 700px'
    const detail =
      'Review the selected configuration before continuing. '.repeat(10)
    const conversationStart = 5
    const messages: ChatItem[] = [
      { type: 'assistant', text: 'Earlier context. '.repeat(35) },
      ...[1, 2, 3].map((index) =>
        cardType === 'proposal'
          ? {
              ...proposal,
              seq: 60 + index,
              title: `Choose setting ${String(index)}`,
              summary: detail,
            }
          : {
              type: 'todo' as const,
              seq: 60 + index,
              title: `Review setting ${String(index)}`,
              detail,
              completed: false,
              resolution: null,
              comment: null,
            },
      ),
    ]
    renderConversationMessages(messages, conversationStart)

    const scroll = requireElement(
      container.querySelector<HTMLDivElement>('.conversation-scroll'),
    )
    scroll.style.height = `${String(viewportHeight ?? 360)}px`
    scroll.style.flex = 'none'
    renderConversationMessages(messages.slice(), conversationStart)

    const moveScrollWithoutDispatch = (scrollTop: number) => {
      act(() => {
        scroll.scrollTop = scrollTop
      })
    }
    const dispatchScroll = () => {
      void act(() => scroll.dispatchEvent(new Event('scroll')))
    }
    const setScrollPosition = (scrollTop: number) => {
      moveScrollWithoutDispatch(scrollTop)
      dispatchScroll()
    }
    const dispatchUserScrollInput = () => {
      void act(() =>
        scroll.dispatchEvent(
          new WheelEvent('wheel', { bubbles: true, deltaY: -1 }),
        ),
      )
    }
    const bottom = scroll.scrollHeight - scroll.clientHeight
    const scrollPosition = nearBottom
      ? Math.max(0, bottom - 40)
      : Math.min(180, bottom)
    setScrollPosition(atBottom ? bottom : scrollPosition)
    const getPendingCards = () =>
      Array.from(
        scroll.querySelectorAll<HTMLElement>(
          '.chat-proposal-card, .chat-todo-card',
        ),
      )
        .map((element) => {
          const rect = element.getBoundingClientRect()
          return {
            element,
            title: element.querySelector('h3')?.textContent,
            top: Math.round(rect.top),
            height: rect.height,
          }
        })
        .filter(
          ({ title }) =>
            title?.startsWith(
              cardType === 'proposal' ? 'Choose setting' : 'Review setting',
            ) === true,
        )
    const before = getPendingCards().filter(
      ({ title }) =>
        title !==
        `${cardType === 'proposal' ? 'Choose' : 'Review'} setting ${String(resolvedSeq - 60)}`,
    )
    const atBottomNow = () =>
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight <= 24
    const wasAtBottom = atBottomNow()
    const scrollBounds = scroll.getBoundingClientRect()
    const intersectsViewport = (top: number, height: number) =>
      top < scrollBounds.bottom && top + height > scrollBounds.top
    const initiallyVisible = before.map(({ top, height }) =>
      intersectsViewport(top, height),
    )
    const getOverlappingChildren = () => {
      const children = Array.from(scroll.children).filter(
        (child): child is HTMLElement => child instanceof HTMLElement,
      )
      const overlappingChildren: string[] = []
      const describeChild = (child: HTMLElement) =>
        child.querySelector('h3')?.textContent ?? child.textContent.slice(0, 40)
      for (const [leftIndex, left] of children.entries()) {
        const leftRect = left.getBoundingClientRect()
        for (const [rightIndex, right] of children.entries()) {
          if (rightIndex <= leftIndex) continue
          const rightRect = right.getBoundingClientRect()
          if (
            leftRect.left < rightRect.right &&
            rightRect.left < leftRect.right &&
            leftRect.top < rightRect.bottom &&
            rightRect.top < leftRect.bottom
          ) {
            overlappingChildren.push(
              `${describeChild(left)}:${String(Math.round(leftRect.top))} overlaps ${describeChild(right)}:${String(Math.round(rightRect.top))}`,
            )
          }
        }
      }
      return overlappingChildren
    }
    const getScrollCompensation = () => ({
      hasChildMarginBlockStart: Array.from(scroll.children).some(
        (child) =>
          child instanceof HTMLElement && child.style.marginBlockStart !== '',
      ),
      hasExtraPaddingBottom:
        scroll.style.getPropertyValue(
          '--conversation-anchor-extra-padding-bottom',
        ) !== '',
    })
    const isResolvedMessage = (
      message: ChatItem,
    ): message is Extract<ChatItem, { type: 'proposal' | 'todo' }> =>
      (message.type === 'proposal' || message.type === 'todo') &&
      message.type === cardType &&
      message.seq === resolvedSeq
    const resolved = messages.find(isResolvedMessage)
    if (resolved === undefined) throw new Error('Expected the card to resolve')
    const settled: ChatItem =
      resolved.type === 'proposal'
        ? { ...resolved, answer: { choice: 0, comment: null } }
        : {
            ...resolved,
            completed: true,
            resolution,
          }
    const isCard = (
      message: ChatItem,
    ): message is Extract<ChatItem, { type: 'proposal' | 'todo' }> =>
      message.type === 'proposal' || message.type === 'todo'
    const remainingCards = messages.filter(
      (message): message is Extract<ChatItem, { type: 'proposal' | 'todo' }> =>
        isCard(message) && !isResolvedMessage(message),
    )
    const surroundingMessages = messages.filter((message) => !isCard(message))
    const originalRemainingTops = before.map(({ top }) => top)
    const stages: number[][] = []
    const stageVisibility: boolean[][] = []
    const bottomStates: boolean[] = []
    const compensationStates: ReturnType<typeof getScrollCompensation>[] = []
    const recordRemainingTops = () => {
      const rects = before.map(({ element }) => element.getBoundingClientRect())
      stages.push(rects.map(({ top }) => Math.round(top)))
      stageVisibility.push(
        rects.map(({ top, height }) => intersectsViewport(top, height)),
      )
      bottomStates.push(atBottomNow())
      compensationStates.push(getScrollCompensation())
    }
    const optimisticMessages = messages.map((message) =>
      isResolvedMessage(message) ? settled : message,
    )
    renderConversationMessages(optimisticMessages, conversationStart)
    recordRemainingTops()
    const afterOptimisticUpdate = getOverlappingChildren()
    renderConversationMessages(
      [...surroundingMessages, settled, ...remainingCards],
      conversationStart,
    )
    recordRemainingTops()
    const afterServerResponse = getOverlappingChildren()
    let userScrollPreservedReadingPosition: boolean | null = null
    let compensationAfterResolutionScroll: ReturnType<
      typeof getScrollCompensation
    > | null = null
    const isScrollCleanup = ['scroll'].includes(cleanupTrigger)
    const extraPaddingAfterServerResponse =
      Number.parseFloat(
        scroll.style.getPropertyValue(
          '--conversation-anchor-extra-padding-bottom',
        ),
      ) || 0
    const requestedScrollDistance =
      requestedResolutionScrollDistance ??
      (atBottom && isScrollCleanup && extraPaddingAfterServerResponse > 0
        ? extraPaddingAfterServerResponse + 32
        : atBottom
          ? 40
          : 20)
    const resolutionScrollDistance = Math.min(
      requestedScrollDistance,
      scroll.scrollTop,
    )
    if (isScrollCleanup) {
      const anchorTitle = before[0]?.title
      const getAnchorTop = () =>
        getPendingCards()
          .find(({ title }) => title === anchorTitle)
          ?.element.getBoundingClientRect().top
      if (atBottom && requestedResolutionScrollDistance !== undefined) {
        moveScrollWithoutDispatch(scroll.scrollHeight - scroll.clientHeight)
      }
      const anchorTopBeforeUserScroll = getAnchorTop()
      const previousScrollTop = scroll.scrollTop
      dispatchUserScrollInput()
      setScrollPosition(previousScrollTop - resolutionScrollDistance)
      compensationAfterResolutionScroll = getScrollCompensation()
      const anchorTopAfterUserScroll = getAnchorTop()
      userScrollPreservedReadingPosition =
        anchorTopBeforeUserScroll !== undefined &&
        anchorTopAfterUserScroll !== undefined &&
        Math.abs(
          anchorTopAfterUserScroll -
            anchorTopBeforeUserScroll -
            resolutionScrollDistance,
        ) <= 0.5
    }
    const notification: ChatItem = {
      type: 'assistant',
      text: 'The selection was recorded.',
    }
    const updatedMessages = [
      ...surroundingMessages,
      settled,
      notification,
      ...remainingCards,
    ]
    renderConversationMessages(updatedMessages, conversationStart)
    recordRemainingTops()
    const afterNotification = getOverlappingChildren()
    const nextResponse: ChatItem = {
      type: 'assistant',
      text: 'The next step is ready.',
    }
    const withNextResponse = [
      ...surroundingMessages,
      settled,
      notification,
      nextResponse,
      ...remainingCards,
    ]
    renderConversationMessages(withNextResponse, conversationStart)
    recordRemainingTops()
    const afterNextResponse = getOverlappingChildren()
    const olderContext: ChatItem = {
      type: 'assistant',
      text: 'Earlier context has loaded.',
    }
    renderConversationMessages(
      [olderContext, ...withNextResponse],
      conversationStart - 1,
    )
    recordRemainingTops()
    const afterDeltaLoad = getOverlappingChildren()
    const remainedAtBottomAfterStages = atBottomNow()
    const compensationBeforeOffscreenScroll = getScrollCompensation()
    const visibleCompensatedCardBeforeOffscreenScroll = before.some(
      ({ element }) => {
        const rect = element.getBoundingClientRect()
        const marginBlockStart =
          Number.parseFloat(element.style.marginBlockStart) || 0
        const compensationTop = rect.top - marginBlockStart
        return (
          element.style.marginBlockStart !== '' &&
          intersectsViewport(compensationTop, marginBlockStart)
        )
      },
    )

    const getVisibleChildren = () =>
      Array.from(scroll.children).flatMap((child, index) => {
        if (!(child instanceof HTMLElement)) return []
        const rect = child.getBoundingClientRect()
        if (!intersectsViewport(rect.top, rect.height)) return []
        return [
          {
            element: child,
            index,
            label:
              child.querySelector('h3')?.textContent ??
              child.textContent.slice(0, 40),
            top: Math.round(rect.top),
          },
        ]
      })
    const offscreenCleanupSteps: {
      visibleChildrenBefore: { index: number; label: string }[]
      visibleChildrenStillVisible: boolean[]
      visibleTopDeltas: (number | null)[]
    }[] = []
    for (let attempt = 0; attempt <= scroll.children.length; attempt += 1) {
      const compensation = getScrollCompensation()
      if (
        !compensation.hasChildMarginBlockStart &&
        !compensation.hasExtraPaddingBottom
      ) {
        break
      }
      const maxScrollTop = scroll.scrollHeight - scroll.clientHeight
      const marginChildren = Array.from(scroll.children).filter(
        (child): child is HTMLElement =>
          child instanceof HTMLElement && child.style.marginBlockStart !== '',
      )
      const extraPaddingBottom =
        Number.parseFloat(
          scroll.style.getPropertyValue(
            '--conversation-anchor-extra-padding-bottom',
          ),
        ) || 0
      const marginScrollTargets = marginChildren.flatMap((child) => {
        const { top, height } = child.getBoundingClientRect()
        const compensation =
          Number.parseFloat(child.style.marginBlockStart) || 0
        return [
          scroll.scrollTop + top - compensation - scrollBounds.bottom - 1,
          scroll.scrollTop + top + height - scrollBounds.top + 1,
        ]
      })
      const maxBeforeBottom = Math.max(0, maxScrollTop - 32)
      const feasibleMarginTarget = marginScrollTargets
        .filter((target) => target >= 0 && target <= maxBeforeBottom)
        .sort(
          (left, right) =>
            Math.abs(left - scroll.scrollTop) -
            Math.abs(right - scroll.scrollTop),
        )[0]
      const targetScrollTop =
        marginChildren.length > 0
          ? (feasibleMarginTarget ?? maxBeforeBottom)
          : Math.max(0, maxScrollTop - extraPaddingBottom - 32)
      dispatchUserScrollInput()
      moveScrollWithoutDispatch(targetScrollTop)
      const visibleBeforeCleanup = getVisibleChildren()
      dispatchScroll()
      const visibleAfterCleanup = getVisibleChildren()
      const visibleAfterByElement = new Map(
        visibleAfterCleanup.map((child) => [child.element, child]),
      )
      offscreenCleanupSteps.push({
        visibleChildrenBefore: visibleBeforeCleanup.map(({ index, label }) => ({
          index,
          label,
        })),
        visibleChildrenStillVisible: visibleBeforeCleanup.map((child) =>
          visibleAfterByElement.has(child.element),
        ),
        visibleTopDeltas: visibleBeforeCleanup.map((child) => {
          const after = visibleAfterByElement.get(child.element)
          return after === undefined ? null : after.top - child.top
        }),
      })
    }
    const afterUserScroll = getOverlappingChildren()
    const compensationAfterOffscreenScroll = getScrollCompensation()
    const expectedBottomAfterResolutionScroll =
      wasAtBottom && (!isScrollCleanup || resolutionScrollDistance <= 24)
    const result = () => ({
      remainingCardCount: before.length,
      remainedAtBottom: remainedAtBottomAfterStages,
      bottomStates,
      userScrollPreservedReadingPosition,
      stageTopDeltas: stages.map((stage) =>
        stage.map((top, cardIndex) => {
          if (initiallyVisible[cardIndex] !== true) return null
          return top - (originalRemainingTops[cardIndex] ?? 0)
        }),
      ),
      stageVisibleStates: stageVisibility.map((stage) =>
        stage.map((visible, cardIndex) =>
          initiallyVisible[cardIndex] === true ? visible : null,
        ),
      ),
      offscreenCleanup: {
        requiredCleanupAssertions:
          requiresOffscreenCleanup === true
            ? {
                compensationPresentBeforeScroll:
                  compensationBeforeOffscreenScroll.hasChildMarginBlockStart ||
                  compensationBeforeOffscreenScroll.hasExtraPaddingBottom,
                compensationRangeVisible:
                  visibleCompensatedCardBeforeOffscreenScroll,
                visibleChildrenObserved: offscreenCleanupSteps.some(
                  ({ visibleChildrenBefore }) =>
                    visibleChildrenBefore.length > 0,
                ),
              }
            : null,
        requiredBottomPaddingCleanup:
          requiresBottomPaddingCleanup === true
            ? {
                paddingPresentAfterServerResponse:
                  compensationStates[1]?.hasExtraPaddingBottom === true,
                paddingRemovedAfterUserScroll:
                  compensationAfterResolutionScroll?.hasExtraPaddingBottom ===
                  resolutionScrollDistance > 24,
                positionPreserved: userScrollPreservedReadingPosition === true,
              }
            : null,
        visibleChildStates: offscreenCleanupSteps.map((step) => ({
          visibleChildrenBefore: step.visibleChildrenBefore,
          visibleChildrenStillVisible: step.visibleChildrenStillVisible,
          visibleTopDeltas: step.visibleTopDeltas,
        })),
        compensation: compensationAfterOffscreenScroll,
      },
      layoutIntegrity: [
        afterOptimisticUpdate,
        afterServerResponse,
        afterNotification,
        afterNextResponse,
        afterDeltaLoad,
        afterUserScroll,
      ],
    })
    const expectedResult = () => ({
      remainingCardCount: 2,
      remainedAtBottom: expectedBottomAfterResolutionScroll,
      bottomStates: [
        wasAtBottom,
        wasAtBottom,
        ...Array.from({ length: 3 }, () => expectedBottomAfterResolutionScroll),
      ],
      userScrollPreservedReadingPosition: isScrollCleanup ? true : null,
      stageTopDeltas: Array.from({ length: 5 }, (_, stageIndex) =>
        originalRemainingTops.map((_, cardIndex) => {
          if (initiallyVisible[cardIndex] !== true) return null
          const expectedScrollDelta =
            isScrollCleanup && stageIndex >= 2
              ? Math.round(resolutionScrollDistance)
              : 0
          return expectedScrollDelta
        }),
      ),
      stageVisibleStates: Array.from({ length: 5 }, (_, stageIndex) =>
        originalRemainingTops.map((_, cardIndex) => {
          if (initiallyVisible[cardIndex] !== true) return null
          const expectedScrollDelta =
            isScrollCleanup && stageIndex >= 2
              ? Math.round(resolutionScrollDistance)
              : 0
          const expectedTop =
            (originalRemainingTops[cardIndex] ?? 0) + expectedScrollDelta
          return intersectsViewport(expectedTop, before[cardIndex]?.height ?? 0)
        }),
      ),
      offscreenCleanup: {
        requiredCleanupAssertions:
          requiresOffscreenCleanup === true
            ? {
                compensationPresentBeforeScroll: true,
                compensationRangeVisible: true,
                visibleChildrenObserved: true,
              }
            : null,
        requiredBottomPaddingCleanup:
          requiresBottomPaddingCleanup === true
            ? {
                paddingPresentAfterServerResponse: true,
                paddingRemovedAfterUserScroll: resolutionScrollDistance > 24,
                positionPreserved: true,
              }
            : null,
        visibleChildStates: offscreenCleanupSteps.map((step) => ({
          visibleChildrenBefore: step.visibleChildrenBefore,
          visibleChildrenStillVisible: step.visibleChildrenBefore.map(
            () => true,
          ),
          visibleTopDeltas: step.visibleChildrenBefore.map(() => 0),
        })),
        compensation: {
          hasChildMarginBlockStart: false,
          hasExtraPaddingBottom: false,
        },
      },
      layoutIntegrity: Array.from({ length: 6 }, () => []),
    })
    expect(result()).toEqual(expectedResult())
  },
)

it.each([
  { formFactor: 'desktop', isMobile: false },
  { formFactor: 'mobile', isMobile: true },
])(
  'keeps reply-waiting cards and todos in the conversation on $formFactor',
  ({ isMobile }) => {
    const pendingQuestionPrompt = {
      header: 'Alert channel',
      question: 'Which alert channel should be enabled?',
      choices: [{ label: 'Email' }, { label: 'Dashboard' }],
      multi_select: false,
      answer: null,
    }
    const messages: ChatItem[] = [
      { type: 'assistant', text: 'The rollout plan is ready.' },
      {
        ...proposal,
        seq: 23,
        title: 'Keep the saved plan',
        answer: { choice: 0, comment: null },
      },
      {
        type: 'question',
        questions: [
          {
            ...pendingQuestionPrompt,
            header: 'Previous retry preference',
            question: 'Which retry preference was selected?',
            answer: 'Email',
          },
        ],
      },
      {
        type: 'todo',
        seq: 24,
        title: 'Confirm the fallback mode',
        detail: null,
        completed: true,
        resolution: 'completed',
        comment: null,
      },
      { type: 'assistant', text: 'The final summary is ready.' },
      {
        ...proposal,
        seq: 21,
        title: 'Choose the rollout interval',
      },
      {
        type: 'question',
        requestId: 'request-rollout-window',
        questions: [pendingQuestionPrompt],
      },
      {
        type: 'permission',
        requestId: 'permission-request-rollout',
        tool: 'Write',
        description: 'Update the rollout configuration.',
      },
      {
        type: 'todo',
        seq: 25,
        title: 'Check the alert destination',
        detail: null,
        completed: false,
        resolution: null,
        comment: null,
      },
    ]
    const answeredMessages = messages.map((message) =>
      message.type === 'proposal' && message.seq === 21
        ? { ...message, answer: { choice: 0, comment: null } }
        : message,
    )
    renderConversationMessages(messages, 0, isMobile)

    const summarizeCards = (root: ParentNode) =>
      Array.from(
        root.querySelectorAll<HTMLElement>(
          '.chat-assistant-message, .chat-question-card, .chat-proposal-card, .chat-permission-card, .chat-todo-card',
        ),
        (element) => {
          if (element.classList.contains('chat-assistant-message')) {
            return `assistant:${element.querySelector('.markdown-message')?.textContent.trim() ?? ''}`
          }
          if (element.classList.contains('chat-question-card')) {
            return `question:${element.querySelector('.chat-question-text')?.textContent ?? ''}`
          }
          if (element.classList.contains('chat-proposal-card')) {
            return `proposal:${element.querySelector('h3')?.textContent ?? ''}`
          }
          if (element.classList.contains('chat-permission-card')) {
            return `permission:${element.querySelector('h2')?.textContent ?? ''}`
          }
          return `todo:${element.querySelector('h2')?.textContent ?? ''}:${element.querySelector('h3')?.textContent ?? ''}`
        },
      )
    const pendingActions = container.querySelector(
      '.conversation-pending-actions',
    )
    const composer = container.querySelector('.conversation-composer')
    const timeline = container.querySelector('.conversation-scroll')

    const getPaneSnapshot = () => [
      timeline === null ? [] : summarizeCards(timeline),
      pendingActions,
      composer?.getAttribute('data-mobile') ?? null,
    ]
    const initialSnapshot = getPaneSnapshot()
    renderConversationMessages(answeredMessages, 0, isMobile)
    const resolvedSnapshot = getPaneSnapshot()
    const expectedSnapshots = [
      [
        [
          'assistant:The rollout plan is ready.',
          'proposal:Keep the saved plan',
          'question:Which retry preference was selected?',
          'todo:To-do · done:Confirm the fallback mode',
          'assistant:The final summary is ready.',
          'proposal:Choose the rollout interval',
          'question:Which alert channel should be enabled?',
          'permission:Permission required',
          'todo:To-do · pending:Check the alert destination',
        ],
        null,
        isMobile ? 'true' : null,
      ],
      [
        [
          'assistant:The rollout plan is ready.',
          'proposal:Keep the saved plan',
          'question:Which retry preference was selected?',
          'todo:To-do · done:Confirm the fallback mode',
          'assistant:The final summary is ready.',
          'proposal:Choose the rollout interval',
          'question:Which alert channel should be enabled?',
          'permission:Permission required',
          'todo:To-do · pending:Check the alert destination',
        ],
        null,
        isMobile ? 'true' : null,
      ],
    ]
    const getSnapshots = () => [initialSnapshot, resolvedSnapshot]
    expect(getSnapshots()).toEqual(expectedSnapshots)
  },
)

it.each([
  { formFactor: 'desktop', isMobile: false },
  { formFactor: 'mobile', isMobile: true },
])(
  'keeps incomplete todos in the conversation scroll on $formFactor',
  ({ isMobile }) => {
    const existingMessages: ChatItem[] = [
      {
        type: 'todo',
        seq: 50,
        title: 'Check the first alert channel',
        detail: null,
        completed: false,
        resolution: null,
        comment: null,
      },
    ]
    renderConversationMessages(existingMessages, 0, isMobile)
    renderConversationMessages(
      [
        ...existingMessages,
        {
          type: 'todo',
          seq: 51,
          title: 'Review the selected alert channel',
          detail: null,
          completed: false,
          resolution: null,
          comment: null,
        },
      ],
      0,
      isMobile,
    )

    const snapshot = () => ({
      pendingActions: container.querySelector('.conversation-pending-actions'),
      todos: Array.from(
        container.querySelectorAll('.conversation-scroll .chat-todo-card h3'),
        (heading) => heading.textContent,
      ),
    })
    expect(snapshot()).toEqual({
      pendingActions: null,
      todos: [
        'Check the first alert channel',
        'Review the selected alert channel',
      ],
    })
  },
)

it.each([
  { cardType: 'proposal', formFactor: 'desktop', isMobile: false },
  { cardType: 'proposal', formFactor: 'mobile', isMobile: true },
  { cardType: 'question', formFactor: 'desktop', isMobile: false },
])(
  'keeps an unanswered $cardType in the conversation with a todo on $formFactor',
  ({ cardType, isMobile }) => {
    const answerableMessage: ChatItem =
      cardType === 'proposal'
        ? {
            ...proposal,
            seq: 52,
            title: 'Choose the alert rollout schedule',
          }
        : {
            type: 'question',
            requestId: 'request-alert-channel',
            questions: [
              {
                ...questionPrompt,
                header: 'Alert channel',
                question: 'Which alert channel should be enabled?',
              },
            ],
          }
    renderConversationMessages(
      [
        answerableMessage,
        {
          type: 'todo',
          seq: 53,
          title: 'Confirm the alert rollout schedule',
          detail: null,
          completed: false,
          resolution: null,
          comment: null,
        },
      ],
      0,
      isMobile,
    )

    const snapshot = () => ({
      cards: Array.from(
        container.querySelectorAll(
          '.conversation-scroll .chat-proposal-card, .conversation-scroll .chat-question-card, .conversation-scroll .chat-todo-card',
        ),
        (card) => card.className,
      ),
      timelineTodos: Array.from(
        container.querySelectorAll('.conversation-scroll .chat-todo-card h3'),
        (heading) => heading.textContent,
      ),
    })
    expect(snapshot()).toEqual({
      cards: [
        cardType === 'proposal' ? 'chat-proposal-card' : 'chat-question-card',
        'chat-todo-card',
      ],
      timelineTodos: ['Confirm the alert rollout schedule'],
    })
  },
)

it('keeps repeated tool summaries attached to their batch when older rows arrive', () => {
  const earlierSummary: ChatItem = {
    type: 'tool_summary',
    summary: 'Read ×2',
    operations: [
      { tool: 'Read', target: 'one.rs', failed: false },
      { tool: 'Read', target: 'two.rs', failed: false },
    ],
  }
  const summary: ChatItem = {
    type: 'tool_summary',
    summary: 'Read ×1',
    operations: [{ tool: 'Read', target: 'one.rs', failed: false }],
  }
  renderConversationMessages([summary], 0)
  const details = requireElement(
    container.querySelector<HTMLDetailsElement>('.chat-tool-summary'),
  )
  act(() => {
    requireElement(details.querySelector<HTMLElement>('summary')).click()
  })

  renderConversationMessages([earlierSummary, summary], 0)

  const snapshot = () =>
    Array.from(
      container.querySelectorAll<HTMLDetailsElement>('.chat-tool-summary'),
      (currentDetails) => ({
        sameDetails: currentDetails === details,
        open: currentDetails.open,
        operationCount: currentDetails.querySelectorAll('li').length,
      }),
    )
  expect(snapshot()).toEqual([
    { sameDetails: false, open: false, operationCount: 2 },
    { sameDetails: true, open: true, operationCount: 1 },
  ])
})

// Rows that look the same when closed.
const lookalikeRows = [
  {
    type: 'tool_summary',
    row: (minute: number): ChatItem => ({
      type: 'tool_summary',
      summary: 'Shell ×1',
      operations: [{ tool: 'exec', target: 'node fixture.js', failed: false }],
      timestamp: `2030-01-02T03:0${String(minute)}:00Z`,
    }),
  },
  {
    type: 'subagent_report',
    row: (minute: number): ChatItem => ({
      type: 'subagent_report',
      agent_id: 'fixture-agent',
      agent_name: 'Explore',
      description: 'Check the fixture',
      text: 'Report.',
      timestamp: `2030-01-02T03:0${String(minute)}:00Z`,
    }),
  },
  {
    type: 'assistant',
    row: (minute: number): ChatItem => ({
      type: 'assistant',
      text: '<details>\n<summary>Log</summary>\n\nBody\n\n</details>',
      timestamp: `2030-01-02T03:0${String(minute)}:00Z`,
    }),
  },
  {
    type: 'question',
    row: (minute: number): ChatItem => ({
      type: 'question',
      cancelled: true,
      questions: [
        {
          question: 'Should the sample report include a chart?',
          choices: [{ label: 'Yes' }, { label: 'No' }],
          multi_select: false,
          answer: null,
        },
      ],
      timestamp: `2030-01-02T03:0${String(minute)}:00Z`,
    }),
  },
]

function foldToggles() {
  return Array.from(
    container.querySelectorAll<HTMLElement>(
      '.chat-tool-summary > summary, .markdown-details-summary, .chat-ended-question-toggle',
    ),
  )
}

function clickFold(position: number) {
  act(() => {
    requireElement(foldToggles()[position] ?? null).click()
  })
}

function foldStates() {
  return foldToggles().map((toggle) =>
    toggle.hasAttribute('aria-expanded')
      ? toggle.getAttribute('aria-expanded') === 'true'
      : toggle.closest('details')?.open,
  )
}

it.each(lookalikeRows)(
  'keeps each $type row opened or closed when older rows arrive',
  ({ row }) => {
    renderConversationMessages([row(2), row(3)], 1)
    clickFold(0)

    renderConversationMessages([row(1), row(2), row(3)], 0)

    expect(foldStates()).toEqual([false, true, false])
  },
)

it.each(lookalikeRows)(
  'keeps each $type row opened or closed when gap rows join the linked window',
  ({ row }) => {
    const render = (
      linkedWindowMessages: readonly ChatItem[],
      newerMessages: readonly ChatItem[],
    ) => {
      renderLinkedWindowView(
        linkedWindowMessages,
        [],
        () => undefined,
        newerMessages,
      )
    }
    render([row(1)], [row(3)])
    clickFold(1)

    render([row(1), row(2), row(3)], [row(4)])

    expect(foldStates()).toEqual([false, false, true, false])
  },
)

it('keeps a subagent report open when its description arrives later', () => {
  const report: ChatItem = {
    type: 'subagent_report',
    agent_id: 'fixture-agent',
    agent_name: 'Explore',
    text: 'Report.',
  }
  renderConversationMessages([report], 0)
  clickFold(0)

  renderConversationMessages(
    [{ ...report, description: 'Check the fixture' }],
    0,
  )

  expect(foldStates()).toEqual([true])
})

it('keeps message rows memoized when linked session metadata changes', async () => {
  const message: ChatItem = {
    type: 'peer',
    direction: 'from',
    session_id: session.id,
    content: [],
  }
  const messages = [message]
  const initialSession = {
    ...session,
    elapsedSeconds: 1,
    task: {
      id: 'fixture-linked-task',
      number: 17,
      title: 'Refresh linked sessions',
      priority: 1,
      isClosed: false,
    },
  }
  const refreshedSession = {
    ...initialSession,
    elapsedSeconds: 2,
    task: {
      id: 'fixture-linked-task',
      number: 17,
      title: 'Refresh linked sessions',
      priority: 1,
      isClosed: true,
    },
  }
  const initialSessions = [initialSession]
  const priorityChangedSession = {
    ...refreshedSession,
    task: { ...refreshedSession.task, priority: 2 },
  }
  const priorityChangedSessions = [priorityChangedSession]
  const onAction = () => Promise.resolve(true)
  const onSelectSession = () => undefined
  const renderMessage = vi.mocked(renderConversationMessage)
  renderMessage.mockClear()
  root = createRoot(container)

  const renderPaneWithTargets = (
    viewSession: Session,
    linkedSessions: readonly Session[],
  ) => {
    act(() => {
      root?.render(
        <SessionLinkContextHarness
          sessions={linkedSessions}
          onSelectSession={onSelectSession}
        >
          <ConversationPaneView
            session={viewSession}
            sessions={linkedSessions}
            messages={messages}
            actions={null}
            loading={false}
            error={null}
            onAction={onAction}
            onSelectSession={onSelectSession}
            isMobile
          />
        </SessionLinkContextHarness>,
      )
    })
  }
  const getSessionLinkSnapshot = () => ({
    messageRowRenderCount: renderMessage.mock.calls.length,
    taskReference:
      document.querySelector('.reference-card-reference')?.textContent ?? null,
  })

  renderPaneWithTargets(initialSession, initialSessions)
  const peerLink = requireElement(
    container.querySelector<HTMLAnchorElement>(
      '.chat-peer-message-from .reference-link',
    ),
  )
  await act(async () => {
    await userEvent.hover(peerLink)
    await new Promise((resolve) => setTimeout(resolve, 250))
  })
  const initial = getSessionLinkSnapshot()

  renderPaneWithTargets(refreshedSession, [refreshedSession])
  const afterUnrelatedRefresh = getSessionLinkSnapshot()

  renderPaneWithTargets(priorityChangedSession, priorityChangedSessions)
  const afterLinkedTaskMetadataChange = getSessionLinkSnapshot()

  const getActual = () => ({
    initial,
    afterUnrelatedRefresh,
    afterLinkedTaskMetadataChange,
  })
  expect(getActual()).toEqual({
    initial: { messageRowRenderCount: 1, taskReference: 'P1 tq-17' },
    afterUnrelatedRefresh: {
      messageRowRenderCount: 1,
      taskReference: 'P1 tq-17',
    },
    afterLinkedTaskMetadataChange: {
      messageRowRenderCount: 1,
      taskReference: 'P2 tq-17',
    },
  })
})

it('keeps an unsent proposal comment when its position changes after refresh', async () => {
  const jsonResponse = (body: unknown) =>
    new Response(JSON.stringify(body), {
      headers: { 'Content-Type': 'application/json' },
    })
  const queuedMessage: ChatItem = {
    type: 'queued_user',
    content: [{ type: 'text', text: 'A fictional queued request.' }],
  }
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(jsonResponse(messagesResponse([proposal])))
    .mockResolvedValueOnce(jsonResponse(actions))
    .mockResolvedValueOnce(
      jsonResponse(messagesResponse([queuedMessage, proposal])),
    )
    .mockResolvedValueOnce(jsonResponse(actions))
  vi.stubGlobal('fetch', fetcher)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={0}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await waitForState(
    () => container.querySelector('.chat-proposal-comment') !== null,
  )
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  setTextareaValue(comment, 'Keep this draft')

  act(() => {
    root?.render(
      <ConversationPane
        session={session}
        refreshKey={1}
        sessionTreeRefreshKey={0}
        onSelectSession={() => undefined}
      />,
    )
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    sameCommentNode:
      comment === container.querySelector('.chat-proposal-comment'),
    commentValue: container.querySelector<HTMLTextAreaElement>(
      '.chat-proposal-comment',
    )?.value,
    requestCount: fetcher.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    sameCommentNode: true,
    commentValue: 'Keep this draft',
    requestCount: 4,
  })
})

it('asks again when the conversation is replaced while the list of own messages loads', async () => {
  const replacedEpoch = 'fixture-reset-epoch'
  const staleList = deferredResponse()
  let replaced = false
  const { ownMessageRequests } = await renderLatestOwnMessage((url) => {
    if (url === ownMessageListUrl) return staleList.response
    if (url.includes('/own-messages?')) {
      return Promise.resolve(jsonResponse(ownMessageList([20])))
    }
    if (url.includes('/messages?from=')) {
      // Only the first refresh finds that the epoch it asked about is gone.
      const epochReset = !replaced
      replaced = true
      return Promise.resolve(
        jsonResponse({
          ...ownMessagePage(100, 'The replaced message.', 0, 0),
          epoch: replacedEpoch,
          epochReset,
        }),
      )
    }
    if (url.includes('around=fixture-own-20')) {
      return Promise.resolve(
        jsonResponse({
          ...ownMessagePage(20, 'An early message.', 1, 79),
          epoch: replacedEpoch,
        }),
      )
    }
    return undefined
  })
  renderPaneWithLink(undefined, 1)
  await settle()

  await staleList.resolve(ownMessageList([10]))
  await settle()
  const requestsBeforeKey = ownMessageRequests()
  dispatchKeyInAct(window, 'ArrowUp', { altKey: true })
  await waitForState(() => highlightedMessageIds().length > 0)

  const actual = () => ({
    requestsBeforeKey,
    highlighted: highlightedMessageIds(),
    ownMessageRequests: ownMessageRequests(),
  })
  const requests = [
    ownMessageListUrl,
    `/api/sessions/sample-session/own-messages?before=100&epoch=${replacedEpoch}`,
  ]
  expect(actual()).toEqual({
    requestsBeforeKey: requests,
    highlighted: ['fixture-own-20'],
    ownMessageRequests: requests,
  })
})

it('does not ask again for the list of own messages on a refresh after it failed', async () => {
  const conversation = {
    engine: 'codex' as const,
    own: [10, 150, 299],
    latestLength: 300,
  }
  const server = conversationServer(conversation)
  const ownMessageRequests = stubConversation((url) =>
    url.includes('/own-messages?')
      ? Promise.resolve(jsonResponse({}, 500))
      : server(url),
  )
  renderCachedPane()
  await waitForMessagePage(() => true, 'fixture-message-299')
  await settle()

  conversation.latestLength = 310
  renderCachedPane({ refreshKey: 1 })
  await waitForMessagePage(() => true, 'fixture-message-309')
  await settle()

  expect(ownMessageRequests()).toEqual([
    '/api/sessions/sample-session/own-messages?before=200',
  ])
})

it.each([
  {
    name: 'resting while the turn runs',
    category: 'in_progress' as const,
    activityStatus: 'working' as const,
    rows: ['Resting until 14:32'],
  },
  {
    name: 'cut off once the turn has stopped',
    category: 'needs_action' as const,
    activityStatus: 'stopped' as const,
    rows: ['Rest cut off'],
  },
])('shows one row for a rest: $name', ({ category, activityStatus, rows }) => {
  const today = (minutes: number) => {
    const date = new Date()
    date.setHours(14, minutes, 0, 0)
    return date.toISOString()
  }
  const rest = { since: today(2), until: today(32) }

  renderView(
    vi.fn().mockResolvedValue(true),
    { ...session, category, activityStatus },
    undefined,
    [
      {
        type: 'tool_summary',
        summary: '',
        items: [{ type: 'rest', state: 'resting', ...rest }],
      },
      { type: 'tool_in_progress', tool: 'sleep', rest },
    ],
  )

  expect(
    Array.from(
      container.querySelectorAll('.chat-tool-summary > summary'),
      (summary) => summary.textContent,
    ),
  ).toEqual(rows)
})

it('redraws the row of a rest when the turn stops', () => {
  const at = (hours: number, minutes: number) =>
    new Date(2030, 8, 11, hours, minutes).toISOString()
  const rowProps = {
    actions,
    actionsReady: true,
    isMobile: false,
    message: {
      type: 'tool_summary' as const,
      summary: '',
      items: [
        {
          type: 'rest' as const,
          state: 'resting' as const,
          since: at(14, 2),
          until: at(14, 32),
        },
      ],
    },
    now: new Date(2030, 8, 11),
    pendingAction: null,
    openInTerminalStatus: null,
    sessionEngine: 'codex' as const,
    onAction: () => Promise.resolve(true),
    onOpenInTerminal: () => undefined,
    onSelectSession: () => undefined,
  }
  const line = () =>
    container.querySelector('.chat-tool-summary > summary')?.textContent

  root = createRoot(container)
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} isTurnRunning />)
  })
  expect(line()).toBe('Resting until 14:32')
  act(() => {
    root?.render(<ConversationMessageRow {...rowProps} isTurnRunning={false} />)
  })

  expect(line()).toBe('Rest cut off')
})
