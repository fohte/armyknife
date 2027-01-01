import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { NewSessionForm } from '#components/new-session-form'
import { NewSessionPanel } from '#components/new-session-panel'
import type { LaunchSessionRequest } from '#new-session-api'
import {
  exampleModelOptions,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'
import type { NewSessionState } from '#use-new-session'
import type { PendingLaunchView } from '#use-session-launch'

let container: HTMLDivElement
let root: Root | null = null

function requireButton(selector: string) {
  const button = container.querySelector<HTMLButtonElement>(selector)
  if (button === null) throw new Error(`Expected button for ${selector}`)
  return button
}

function makeState(overrides: Partial<NewSessionState> = {}): NewSessionState {
  return {
    directoryQuery: '',
    directories: exampleSessionDirectories,
    selectedDirectory: exampleSessionDirectories[0] ?? null,
    engine: 'claude',
    engineOptions: {
      claude: {
        modelOptions: exampleModelOptions,
        isLoading: false,
        error: null,
        selectedModel: null,
        selectedEffort: null,
        activeModelOption: exampleModelOptions.models[0],
      },
      codex: {
        modelOptions: exampleModelOptions,
        isLoading: false,
        error: null,
        selectedModel: null,
        selectedEffort: null,
        activeModelOption: exampleModelOptions.models[0],
      },
    },
    startFrom: { kind: 'no-worktree' },
    vibe: {
      on: false,
      access: 'allowed',
      note: null,
      press: () => undefined,
      dismissNote: () => undefined,
      retry: () => undefined,
    },
    initialMessage: '',
    attachments: [],
    attachmentError: null,
    isProcessingAttachments: false,
    isPreparingLaunch: false,
    restoredAt: null,
    skillSuggestions: [],
    isLoadingDirectories: false,
    directoryError: null,
    launchError: null,
    setLaunchError: () => undefined,
    setDirectoryQuery: () => undefined,
    chooseDirectory: () => undefined,
    setEngine: () => undefined,
    chooseModelFor: () => undefined,
    chooseEffortFor: () => undefined,
    retryModelOptions: () => undefined,
    setStartFrom: () => undefined,
    setInitialMessage: () => undefined,
    addAttachments: () => undefined,
    removeAttachment: () => undefined,
    start: () => Promise.resolve(),
    clearDraft: () => undefined,
    reset: () => undefined,
    ...overrides,
  }
}

function dispatchFileEvent(target: Element, type: string, file: File) {
  const event = new Event(type, { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'dataTransfer', {
    value: { types: ['Files'], files: [file], dropEffect: 'none' },
  })
  act(() => {
    target.dispatchEvent(event)
  })
  return event
}

function makePendingLaunch(
  requestOverrides: Partial<LaunchSessionRequest> = {},
): PendingLaunchView {
  return {
    request: {
      directory: exampleSessionDirectories[0]?.path ?? '',
      engine: 'claude',
      worktree: false,
      initialMessage: 'A sent first message',
      ...requestOverrides,
    },
    startedAt: new Date('2026-05-06T12:03:00Z').getTime(),
  }
}

function PendingLaunchFocusForm() {
  const [pendingLaunch, setPendingLaunch] = useState<PendingLaunchView | null>(
    null,
  )
  const [error, setError] = useState<string | null>(null)
  const { request } = makePendingLaunch()
  const state = makeState({
    initialMessage: request.initialMessage ?? '',
    launchError: error,
    setLaunchError: setError,
    start: (onStart) => {
      onStart(request)
      return Promise.resolve()
    },
  })

  return (
    <>
      <NewSessionForm
        state={state}
        pendingLaunch={pendingLaunch}
        onClose={() => undefined}
        onStart={(launchRequest) => {
          setPendingLaunch({
            request: launchRequest,
            startedAt: new Date('2026-05-06T12:03:00Z').getTime(),
          })
        }}
      />
      <button
        className="test-fail-launch"
        onClick={() => {
          setPendingLaunch(null)
          setError('The session could not be started.')
        }}
        type="button"
      >
        Fail launch
      </button>
    </>
  )
}

function StatefulSkillForm() {
  const [initialMessage, setInitialMessage] = useState('/')
  const state = makeState({
    initialMessage,
    skillSuggestions: [
      { name: 'design-flow', description: 'Help shape a design.' },
      { name: 'debug-flow', description: 'Investigate a failure.' },
    ],
    setInitialMessage,
  })
  return (
    <NewSessionForm
      state={state}
      onClose={() => undefined}
      onStart={() => undefined}
    />
  )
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
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it.each([
  {
    name: 'PC header shows only New session',
    isMobile: false,
    expected: [{ label: null, text: 'New session' }],
  },
  {
    name: 'iPhone header shows Back to Inbox and New session',
    isMobile: true,
    expected: [
      { label: 'Back to Inbox', text: '' },
      { label: null, text: 'New session' },
    ],
  },
])('$name', ({ isMobile, expected }) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <NewSessionForm
        state={makeState()}
        isMobile={isMobile}
        mobileUpdateNotice={<div className="mobile-update-notice">Update</div>}
        onClose={() => undefined}
        onStart={() => undefined}
      />,
    )
  })

  const header = container.querySelector('header')
  if (header === null) throw new Error('New session header was not rendered')
  const headerContents = Array.from(header.children, (element) => ({
    label: element.getAttribute('aria-label'),
    text: element.textContent.trim(),
  }))
  expect(headerContents).toEqual(expected)
})

it.each([
  {
    name: 'PC pane focuses the input when it opens',
    isMobile: false,
    expectedFocused: true,
  },
  {
    name: 'iPhone pane leaves the input unfocused when it opens',
    isMobile: true,
    expectedFocused: false,
  },
])('$name', ({ isMobile, expectedFocused }) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <NewSessionForm
        state={makeState()}
        isMobile={isMobile}
        onClose={() => undefined}
        onStart={() => undefined}
      />,
    )
  })

  const input = container.querySelector<HTMLTextAreaElement>(
    'textarea[aria-label="First message"]',
  )
  const snapshot = () => ({ isFocused: document.activeElement === input })
  expect(snapshot()).toEqual({ isFocused: expectedFocused })
})

it.each([
  {
    name: 'dragging files over the + screen shows the drop overlay',
    isMobile: false,
    pendingLaunch: null,
    isPreparingLaunch: false,
    events: ['dragenter'],
    expected: {
      overlay: 'Drop images to attach to the first message',
      attachments: [],
      dragoverPrevented: null,
      dropPrevented: null,
    },
  },
  {
    name: "dropping files adds them to the first message's attachments",
    isMobile: false,
    pendingLaunch: null,
    isPreparingLaunch: false,
    events: ['dragenter', 'dragover', 'drop'],
    expected: {
      overlay: null,
      attachments: [{ name: 'diagram.png', type: 'image/png' }],
      dragoverPrevented: true,
      dropPrevented: true,
    },
  },
  {
    name: 'dragging leaves hide the overlay',
    isMobile: false,
    pendingLaunch: null,
    isPreparingLaunch: false,
    events: ['dragenter', 'dragleave'],
    expected: {
      overlay: null,
      attachments: [],
      dragoverPrevented: null,
      dropPrevented: null,
    },
  },
  {
    name: 'iPhone ignores dropped files',
    isMobile: true,
    pendingLaunch: null,
    isPreparingLaunch: false,
    events: ['dragenter', 'drop'],
    expected: {
      overlay: null,
      attachments: [],
      dragoverPrevented: null,
      dropPrevented: false,
    },
  },
  {
    name: 'dropping while the session starts is ignored',
    isMobile: false,
    pendingLaunch: makePendingLaunch(),
    isPreparingLaunch: false,
    events: ['dragenter', 'drop'],
    expected: {
      overlay: null,
      attachments: [],
      dragoverPrevented: null,
      dropPrevented: false,
    },
  },
  {
    name: 'dropping while attachment encoding is pending is ignored',
    isMobile: false,
    pendingLaunch: null,
    isPreparingLaunch: true,
    events: ['dragenter', 'drop'],
    expected: {
      overlay: null,
      attachments: [],
      dragoverPrevented: null,
      dropPrevented: false,
    },
  },
])(
  '$name',
  ({ isMobile, pendingLaunch, isPreparingLaunch, events, expected }) => {
    const file = new File(['image'], 'diagram.png', { type: 'image/png' })
    const addAttachments = vi.fn<(files: File[]) => void>()
    root = createRoot(container)
    act(() => {
      root?.render(
        <NewSessionForm
          state={makeState({ addAttachments, isPreparingLaunch })}
          isMobile={isMobile}
          pendingLaunch={pendingLaunch}
          onClose={() => undefined}
          onStart={() => undefined}
        />,
      )
    })

    const view = container.querySelector('.new-session-view')
    if (view === null) throw new Error('Expected new session view')
    let dragOverEvent: Event | null = null
    let dropEvent: Event | null = null
    for (const type of events) {
      const event = dispatchFileEvent(view, type, file)
      if (type === 'dragover') dragOverEvent = event
      if (type === 'drop') dropEvent = event
    }

    const snapshot = () => ({
      overlay:
        container.querySelector('.new-session-drop-target')?.textContent ??
        null,
      attachments: addAttachments.mock.calls.flatMap(([files]) =>
        files.map(({ name, type }) => ({ name, type })),
      ),
      dragoverPrevented: dragOverEvent?.defaultPrevented ?? null,
      dropPrevented: dropEvent?.defaultPrevented ?? null,
    })
    expect(snapshot()).toEqual(expected)
  },
)

it.each([
  { name: 'the Directory field can be changed while idle', expected: false },
  {
    name: 'the Directory field is locked while images are being prepared',
    isProcessingAttachments: true,
    expected: true,
  },
  {
    name: 'the Directory field is locked while the launch is being prepared',
    isPreparingLaunch: true,
    expected: true,
  },
  {
    name: 'the Directory field is locked while a launch is pending',
    launchPending: true,
    expected: true,
  },
])(
  '$name',
  ({
    isProcessingAttachments = false,
    isPreparingLaunch = false,
    launchPending = false,
    expected,
  }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <NewSessionPanel
          place="pane"
          state={makeState({ isProcessingAttachments, isPreparingLaunch })}
          launchPending={launchPending}
          onClose={() => undefined}
          onStart={() => undefined}
        />,
      )
    })

    expect(requireButton('[aria-label^="Change directory"]').disabled).toBe(
      expected,
    )
  },
)

async function startSessionFromInput() {
  root = createRoot(container)
  act(() => root?.render(<PendingLaunchFocusForm />))

  const input = container.querySelector<HTMLTextAreaElement>(
    'textarea[aria-label="First message"]',
  )
  if (input === null) throw new Error('Expected first message field')
  input.focus()
  await act(async () => {
    await userEvent.click(requireButton('[aria-label="Start session"]'))
  })
}

it('shows the sent message and starting status after using the send button', async () => {
  await startSessionFromInput()
  const line = container.querySelector('.async-action-item--line')
  const snapshot = () => ({
    message: container.querySelector('.chat-user-message')?.textContent ?? null,
    line: Array.from(line?.querySelectorAll('strong, span') ?? [])
      .map((element) => element.textContent)
      .join(' '),
    replyPlaceholder: container.querySelector<HTMLTextAreaElement>(
      '[aria-label="Message"]',
    )?.placeholder,
    replyDisabled: container.querySelector<HTMLTextAreaElement>(
      '[aria-label="Message"]',
    )?.disabled,
    startButton: container.querySelector('[aria-label="Start session"]'),
  })
  expect(snapshot()).toEqual({
    message: 'A sent first message',
    line: 'Starting Claude Code in /Users/example/work/service… You can leave this page. We’ll let you know when it starts.',
    replyPlaceholder: 'Reply once the session starts',
    replyDisabled: true,
    startButton: null,
  })
})

it('focuses the starting view after using the send button', async () => {
  await startSessionFromInput()
  const timeline = container.querySelector<HTMLElement>(
    '.new-session-starting-timeline',
  )
  const snapshot = () => ({
    isFocused: document.activeElement === timeline,
    tabIndex: timeline?.tabIndex ?? null,
  })
  expect(snapshot()).toEqual({ isFocused: true, tabIndex: -1 })
})

it('restores input focus after a launch failure', async () => {
  await startSessionFromInput()

  await act(async () => {
    await userEvent.click(requireButton('.test-fail-launch'))
  })
  const restoredInput = container.querySelector<HTMLTextAreaElement>(
    'textarea[aria-label="First message"]',
  )
  const snapshot = () => ({
    isFocused: document.activeElement === restoredInput,
    message: restoredInput?.value ?? null,
  })
  expect(snapshot()).toEqual({
    isFocused: true,
    message: 'A sent first message',
  })
})

it('suggests and inserts skills in the first message field', async () => {
  root = createRoot(container)
  act(() => root?.render(<StatefulSkillForm />))

  const textarea = container.querySelector<HTMLTextAreaElement>(
    'textarea[aria-label="First message"]',
  )
  if (textarea === null) throw new Error('Expected first message field')
  await act(async () => {
    await userEvent.click(textarea)
    await userEvent.keyboard('{ArrowDown}{Enter}')
  })

  const snapshot = () => ({
    draft: textarea.value,
    skillOptionCount: container.querySelectorAll(
      '[aria-label="Available skills"] [role="option"]',
    ).length,
  })
  expect(snapshot()).toEqual({
    draft: '/debug-flow ',
    skillOptionCount: 0,
  })
})
