import '#index.css'

import { act, type ReactNode, useEffect } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import {
  AsyncActionFeedbackProvider,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { stubOutputSources } from '#command-outputs-fixtures.test'
import type { RunningCommand } from '#command-runs'
import type { CodeBlockRunState } from '#components/code-block-toolbar'
import { CommandCode } from '#components/command-code'
import { renderConversationMessage } from '#components/conversation-message'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import {
  MarkdownMessage,
  MarkdownSessionLinksProvider,
} from '#components/markdown-message'
import { useCommandActions } from '#components/use-command-actions'
import { useConversationPaneKeyboard } from '#components/use-conversation-pane-keyboard'
import { SessionOperationProvider } from '#session-operation-context'

vi.mock('./syntax-highlighter', () => ({
  highlightCode: () => Promise.resolve(null),
}))

const MESSAGE = 'Run `! echo first` now.'

let container: HTMLDivElement
let root: Root
let requests: { url: string; body: unknown }[]
let executions: ((response: Response) => void)[]
let previewResponse: () => Response | Promise<Response>
const interrupt = vi.fn()
let feedback: ReturnType<typeof useOptionalAsyncActionFeedback>
let sources: ReturnType<typeof stubOutputSources>

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  // `setTimeout` stays real, for the responses to be read and the frame to
  // open and close.
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'Date'] })
  requests = []
  executions = []
  previewResponse = () => json({ cwd: '~/src/example' })
  interrupt.mockReset()
  sources = stubOutputSources()
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = input instanceof Request ? input.url : String(input)
      // Read once for all commands, so it is left out of what a command sends.
      if (url.endsWith('/api/shell-commands')) {
        return Promise.resolve(json({ commands: ['echo', 'git'] }))
      }
      const body = typeof init?.body === 'string' ? init.body : '{}'
      requests.push({
        url: url.replace('/api/sessions/sample-session/', ''),
        body: JSON.parse(body) as unknown,
      })
      if (url.endsWith('/commands/execute')) {
        return Promise.resolve(json({ runId: 'run-1' }))
      }
      if (url.endsWith('/cancel')) return Promise.resolve(json({}))
      if (url.includes('/commands/runs/')) {
        return new Promise<Response>((resolve) => {
          executions.push(resolve)
        })
      }
      return Promise.resolve(previewResponse())
    }),
  )
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

function Probe() {
  feedback = useOptionalAsyncActionFeedback()
  return null
}

function ReplyField() {
  const onKeyDown = useConversationPaneKeyboard({
    isMobile: false,
    canInterrupt: true,
    interruptPending: false,
    interrupt,
    updateDraft: () => undefined,
    sendMessage: () => Promise.resolve(),
  })
  return <textarea aria-label="Reply" onKeyDown={onKeyDown} />
}

function mount(children: ReactNode) {
  act(() => {
    root.render(
      <SessionOperationProvider>
        <AsyncActionFeedbackProvider>
          <Probe />
          {children}
          <ReplyField />
        </AsyncActionFeedbackProvider>
      </SessionOperationProvider>,
    )
  })
}

function render(messages: string[] = [MESSAGE], isMobile = false) {
  mount(
    <MarkdownSessionLinksProvider sessions={[]} isMobile={isMobile}>
      {messages.map((message, index) => (
        <MarkdownMessage
          key={index}
          sessionId="sample-session"
          onCommandExecuted={() => Promise.resolve(3)}
        >
          {message}
        </MarkdownMessage>
      ))}
    </MarkdownSessionLinksProvider>,
  )
}

const flush = (milliseconds = 20) =>
  act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, milliseconds))
  })

// Longer than the frame takes to open or to close.
const settle = () => flush(500)

const advance = async (seconds: number) => {
  await act(async () => vi.advanceTimersByTimeAsync(seconds * 1_000))
  await flush()
}

function element(selector: string) {
  const found = document.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`Expected ${selector}`)
  return found
}

const command = () => element('.command-code')
const label = () => command().getAttribute('aria-label')
const frame = () =>
  document.querySelector('.command-frame')?.textContent ?? null
const focused = () =>
  document.activeElement === document.querySelector('.command-code')
    ? 'the command'
    : document.activeElement?.textContent

async function click(selector: string) {
  await act(async () => userEvent.click(element(selector)))
  await flush()
}

async function press(key: string) {
  await act(async () => userEvent.keyboard(key))
  await flush()
}

async function leave() {
  await act(async () => {
    await userEvent.unhover(command())
  })
  act(() => {
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur()
    }
  })
}

async function finish(result: object) {
  const resolve = executions.shift()
  if (resolve === undefined) throw new Error('Expected an execution')
  resolve(json({ status: 'finished', ...result }))
  await flush()
}

const urls = () => requests.map(({ url }) => url)

it('opens the frame on hover and closes it after the pointer leaves', async () => {
  render()
  const seen: unknown[] = [frame()]
  await act(async () => userEvent.hover(command()))
  await settle()
  seen.push(frame())
  await leave()
  await settle()
  seen.push(frame(), urls())

  expect(seen).toEqual([
    null,
    'in ~/src/exampleRunCopy',
    null,
    ['commands/preview'],
  ])
})

it('is reached and left with the keyboard', async () => {
  render()
  const seen: unknown[] = []
  act(() => {
    command().focus()
  })
  await settle()
  await press('{Enter}')
  seen.push(focused())
  await press('{Escape}')
  await settle()
  seen.push(frame(), focused(), interrupt.mock.calls.length)

  expect(seen).toEqual(['Run', null, 'the command', 0])
})

it('closes the frame with Escape while the command has the focus', async () => {
  render()
  act(() => {
    command().focus()
  })
  await settle()
  const seen: unknown[] = [frame()]
  await press('{Escape}')
  await settle()
  seen.push(frame(), focused())

  expect(seen).toEqual(['in ~/src/exampleRunCopy', null, 'the command'])
})

it('gives the focus back to the command when the preview fails while counting', async () => {
  let fail: (response: Response) => void = () => undefined
  render()
  await click('.command-code')
  previewResponse = () =>
    new Promise((resolve) => {
      fail = resolve
    })
  await click('.command-frame-run')
  const seen: unknown[] = [focused()]
  fail(json({ error: 'session has ended' }, 409))
  await flush()
  seen.push(focused())
  await leave()
  await settle()
  seen.push(frame())

  expect(seen).toEqual(['Cancel', 'the command', null])
})

it('copies the command without its marker', async () => {
  const writeText = vi
    .spyOn(navigator.clipboard, 'writeText')
    .mockResolvedValue(undefined)
  render()
  await click('.command-code')
  await click('.command-frame .syntax-code-block-copy-button')

  expect(writeText.mock.calls).toEqual([['echo first']])
})

it('counts down, runs, keeps the result after leaving, and runs again', async () => {
  render()
  const seen: unknown[] = []
  await click('.command-code')
  seen.push(frame(), focused())
  await click('.command-frame-run')
  seen.push(frame(), focused(), label())
  await advance(1)
  render([MESSAGE, 'A newer message.'])
  seen.push(frame())
  await advance(2)
  seen.push(focused(), label(), frame())
  await finish({ exitCode: 0, succeeded: true, timedOut: false })
  seen.push(label(), frame())
  render([])
  render()
  seen.push(label())
  await click('.command-code')
  await act(async () =>
    userEvent.click(element('.command-frame button:first-of-type')),
  )
  seen.push(frame(), feedback?.pendingCommandOutputActionIds, requests)

  const request = { messageText: MESSAGE, commands: ['echo first'] }
  expect(seen).toEqual([
    'in ~/src/exampleRunCopy',
    'Run',
    'in ~/src/exampleRuns in 3 sCancel',
    'Cancel',
    '! echo first, run',
    'in ~/src/exampleRuns in 2 sCancel',
    'the command',
    '! echo first, running',
    'in ~/src/exampleRunning 0:00CancelCopy',
    '! echo first, ran',
    'RanShow outputRun againCopy',
    '! echo first, ran',
    null,
    [0],
    [
      { url: 'commands/preview', body: request },
      { url: 'commands/preview', body: request },
      { url: 'commands/execute', body: request },
      { url: 'commands/runs/run-1', body: {} },
      { url: 'commands/preview', body: request },
    ],
  ])
})

function RunList({ runs }: { runs: RunningCommand[] }) {
  const commandRuns = useOptionalAsyncActionFeedback()?.commandRuns
  const { followRunningCommand } = useCommandActions()
  useEffect(() => {
    commandRuns?.receive(runs, followRunningCommand)
  }, [commandRuns, followRunningCommand, runs])
  return null
}

it('shows a command that another page started, also when retried', async () => {
  const running: RunningCommand = {
    runId: 'run-1',
    sessionId: 'sample-session',
    sessionTitle: 'Sample session',
    messageText: MESSAGE,
    commands: ['echo first'],
    startedAt: Date.now() - 65_000,
    cancelling: false,
  }
  const show = (runs: RunningCommand[]) => {
    mount(
      <>
        <MarkdownSessionLinksProvider sessions={[]} isMobile={false}>
          <MarkdownMessage sessionId="sample-session">
            {MESSAGE}
          </MarkdownMessage>
        </MarkdownSessionLinksProvider>
        <RunList runs={runs} />
      </>,
    )
  }
  const records = () =>
    feedback?.actions.map(({ status, createdAt }) => ({ status, createdAt }))

  show([running])
  await flush()
  const seen: unknown[] = [label(), records(), feedback?.toastIds, urls()]
  await click('.command-code')
  seen.push(frame())
  show([])
  await flush()
  await finish({ exitCode: 1, succeeded: false, timedOut: false })
  seen.push(label())
  act(() => {
    const id = feedback?.actions[0]?.id
    if (id !== undefined) feedback?.retry(id)
  })
  await flush()
  await finish({ exitCode: 0, succeeded: true, timedOut: false })
  seen.push(label(), records(), urls())

  expect(seen).toEqual([
    '! echo first, running',
    [{ status: 'runningCommand', createdAt: running.startedAt }],
    [],
    [],
    'in ~/src/exampleRunning 1:05CancelCopy',
    '! echo first, exit 1',
    '! echo first, ran',
    [{ status: 'ranCommand', createdAt: running.startedAt }],
    [
      'commands/preview',
      'commands/runs/run-1',
      'commands/execute',
      'commands/runs/run-1',
    ],
  ])
})

it('cancels a command that another page started', async () => {
  const running: RunningCommand = {
    runId: 'run-1',
    sessionId: 'sample-session',
    sessionTitle: 'Sample session',
    messageText: MESSAGE,
    commands: ['echo first'],
    startedAt: Date.now(),
    cancelling: false,
  }
  const show = (runs: RunningCommand[]) => {
    mount(
      <>
        <MarkdownSessionLinksProvider sessions={[]} isMobile={false}>
          <MarkdownMessage sessionId="sample-session">
            {MESSAGE}
          </MarkdownMessage>
        </MarkdownSessionLinksProvider>
        <RunList runs={runs} />
      </>,
    )
  }

  show([running])
  await flush()
  await click('.command-code')
  await click('.command-frame-stop')
  const seen: unknown[] = [frame(), focused()]
  show([])
  await flush()
  await finish({ status: 'cancelled' })
  seen.push(frame(), label(), urls())

  expect(seen).toEqual([
    'in ~/src/exampleCancelling…Copy',
    'Copy',
    'CancelledRun againCopy',
    '! echo first, cancelled',
    ['commands/preview', 'commands/runs/run-1/cancel', 'commands/runs/run-1'],
  ])
})

it.each([
  {
    name: 'a non-zero exit',
    result: { exitCode: 1, succeeded: false, timedOut: false },
    expected: '! echo first, exit 1',
  },
  {
    name: 'a timeout',
    result: { exitCode: 124, succeeded: false, timedOut: true },
    expected: '! echo first, timed out',
  },
  {
    name: 'a cancelled run',
    result: { status: 'cancelled' },
    expected: '! echo first, cancelled',
  },
])('marks $name on the command', async ({ result, expected }) => {
  render()
  await click('.command-code')
  await click('.command-frame-run')
  await advance(3)
  await finish(result)

  expect(label()).toEqual(expected)
})

it('cancels with Cancel and gives the focus back to Run', async () => {
  render()
  await click('.command-code')
  await click('.command-frame-run')
  await click('.command-frame-cancel')
  const seen: unknown[] = [focused()]
  await advance(5)
  seen.push(frame(), urls())

  expect(seen).toEqual([
    'Run',
    'in ~/src/exampleRunCopy',
    ['commands/preview', 'commands/preview'],
  ])
})

it('keeps the frame while counting, and Escape only cancels', async () => {
  render()
  await click('.command-code')
  await click('.command-frame-run')
  await leave()
  await settle()
  const seen: unknown[] = [frame()]
  act(() => {
    element('textarea').focus()
  })
  await press('{Escape}')
  seen.push(frame(), interrupt.mock.calls.length)
  await settle()
  await advance(5)
  seen.push(frame(), urls())

  expect(seen).toEqual([
    'in ~/src/exampleRuns in 3 sCancel',
    'in ~/src/exampleRunCopy',
    0,
    null,
    ['commands/preview', 'commands/preview'],
  ])
})

it('shows no toast for a failed preview until Run is pressed', async () => {
  previewResponse = () => json({ error: 'session has ended' }, 409)
  render()
  await click('.command-code')
  const reported = () =>
    feedback?.actions.map(({ status, error }) => [status, error])
  const seen: unknown[] = [frame(), reported()]
  await click('.command-frame-run')
  await advance(5)
  seen.push(frame(), label(), reported(), urls())

  expect(seen).toEqual([
    'RunCopy',
    [],
    'RunCopy',
    '! echo first, run',
    [['commandFailed', 'session has ended']],
    ['commands/preview', 'commands/preview'],
  ])
})

it('puts the frame of a command in a dialog into the dialog', async () => {
  mount(
    <dialog open>
      <MarkdownMessage sessionId="sample-session">{MESSAGE}</MarkdownMessage>
    </dialog>,
  )
  await click('.command-code')

  expect(element('dialog').contains(element('.command-frame'))).toBe(true)
})

it('opens a sheet on a phone, and stops counting when it is closed', async () => {
  render([MESSAGE], true)
  const seen: unknown[] = []
  await click('.command-code')
  seen.push(element('[role="dialog"]').getAttribute('aria-label'), frame())
  await click('.command-frame-run')
  act(() => {
    element('.mobile-sheet-overlay').click()
  })
  await advance(5)
  seen.push(frame(), urls())

  expect(seen).toEqual([
    'Command',
    'in ~/src/exampleRunCopy',
    null,
    ['commands/preview', 'commands/preview'],
  ])
})

it('keeps a command running after the sheet is closed', async () => {
  render([MESSAGE], true)
  await click('.command-code')
  await click('.command-frame-run')
  await advance(3)
  act(() => {
    element('.mobile-sheet-overlay').click()
  })
  await finish({ exitCode: 0, succeeded: true, timedOut: false })

  const seen: unknown[] = []
  seen.push(frame(), label(), urls())
  expect(seen).toEqual([
    null,
    '! echo first, ran',
    [
      'commands/preview',
      'commands/preview',
      'commands/execute',
      'commands/runs/run-1',
    ],
  ])
})

it('keeps a command running when Escape closes its frame', async () => {
  render()
  await click('.command-code')
  await click('.command-frame-run')
  await advance(3)
  await press('{Escape}')
  await settle()

  const snapshot = () => ({ frame: frame(), label: label(), urls: urls() })
  expect(snapshot()).toEqual({
    frame: null,
    label: '! echo first, running',
    urls: [
      'commands/preview',
      'commands/preview',
      'commands/execute',
      'commands/runs/run-1',
    ],
  })
})

// A question with a command in its choice.
function renderQuestion(onAction: () => Promise<boolean>) {
  mount(
    <MarkdownCommandContextProvider
      sessionId="sample-session"
      sessionTitle="Sample"
    >
      {renderConversationMessage({
        actions: {
          message: true,
          answerQuestion: true,
          interrupt: true,
          openInTerminal: true,
          rewind: false,
        },
        actionsReady: true,
        isMobile: false,
        message: {
          type: 'question',
          requestId: 'sample-request',
          questions: [
            {
              question: 'Which one?',
              choices: [{ label: 'Run `! echo first`' }],
              multi_select: false,
              answer: null,
            },
          ],
        },
        pendingAction: null,
        openInTerminalStatus: null,
        onAction,
        onOpenInTerminal: () => undefined,
        onSelectSession: () => undefined,
        sessionEngine: 'claude',
        sessionId: 'sample-session',
      })}
    </MarkdownCommandContextProvider>,
  )
}

it('opens the frame of a command in a choice without choosing it', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderQuestion(onAction)
  await click('.command-code')

  const seen: unknown[] = []
  seen.push(frame(), onAction.mock.calls.length)
  expect(seen).toEqual(['in ~/src/exampleRunCopy', 0])
})

it('closes only the frame of a command in a question with Escape', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  renderQuestion(onAction)
  const seen: unknown[] = []
  const see = () => seen.push([frame(), focused(), onAction.mock.calls.length])
  act(() => {
    command().focus()
  })
  await settle()
  await press('{Escape}')
  see()
  await press('{Enter}')
  see()
  await press('{Escape}')
  see()
  // With the frame closed, the key is the question's again, and skips it.
  await press('{Escape}')
  seen.push(onAction.mock.calls.length)

  const closed = [null, 'the command', 0]
  expect(seen).toEqual([
    closed,
    ['in ~/src/exampleRunCopy', 'Run', 0],
    closed,
    1,
  ])
})

it('leaves Escape to the page while the frame is only hovered open', async () => {
  render()
  await act(async () => userEvent.hover(command()))
  await settle()
  const reached: boolean[] = []
  const listen = (event: KeyboardEvent) => {
    reached.push(event.defaultPrevented)
  }
  window.addEventListener('keydown', listen)
  await press('{Escape}')
  window.removeEventListener('keydown', listen)

  // It reaches the page, and nothing has taken it on the way.
  expect(reached).toEqual([false])
})

it('leaves the directory empty when the frame is reopened and it cannot be read', async () => {
  render()
  const seen: unknown[] = []
  await click('.command-code')
  seen.push(frame())
  await leave()
  await settle()
  previewResponse = () => json({ error: 'session has ended' }, 409)
  await click('.command-code')
  seen.push(frame())

  expect(seen).toEqual(['in ~/src/exampleRunCopy', 'RunCopy'])
})

it('keeps the focus in the sheet when the count ends', async () => {
  render([MESSAGE], true)
  await click('.command-code')
  await click('.command-frame-run')
  await advance(3)

  expect(focused()).toEqual('Copy')
})

it('keeps the width of a command in every state', () => {
  const states: CodeBlockRunState[] = [
    { status: 'idle' },
    { status: 'running', elapsedSeconds: 1 },
    { status: 'succeeded' },
    { status: 'failed', exitCode: 1 },
    { status: 'timedOut' },
    { status: 'cancelled' },
  ]
  mount(
    states.map((state) => (
      <p key={state.status}>
        <CommandCode code="git status" state={state} />
      </p>
    )),
  )

  const widths = Array.from(
    document.querySelectorAll('.command-code'),
    (button) => button.getBoundingClientRect().width,
  )

  expect(widths).toEqual(states.map(() => widths[0]))
})

it('wraps a long command inside its button', () => {
  mount(
    <p style={{ width: 200 }}>
      <CommandCode
        code="./scripts/smoke.sh --output /sample/workspace/with/a/long/path/result.json"
        state={{ status: 'idle' }}
      />
    </p>,
  )
  const paragraph = element('p').getBoundingClientRect()
  const button = command().getBoundingClientRect()

  const seen: unknown[] = []
  seen.push(
    button.right <= paragraph.right,
    button.height > 2 * parseFloat(getComputedStyle(command()).lineHeight) - 1,
  )
  expect(seen).toEqual([true, true])
})

it('shows the output in the frame, connected only while the frame is open', async () => {
  const output = () =>
    document.querySelector('.command-output')?.textContent ?? null
  const print = async () => {
    act(() => {
      sources.at(-1)?.send('run-1', 'first\n')
    })
    await flush()
  }
  const closed = () => sources.map((source) => source.closed)
  render()
  await click('.command-code')
  await click('.command-frame-run')
  await advance(3)
  await print()
  const seen: unknown[] = [output(), closed()]
  await press('{Escape}')
  await settle()
  seen.push(output(), closed())
  await click('.command-code')
  await print()
  seen.push(output(), closed())
  await finish({ exitCode: 0, succeeded: true, timedOut: false })
  seen.push(output(), closed())

  expect(seen).toEqual([
    'first\n',
    [false],
    null,
    [true],
    'first\n',
    [true, false],
    null,
    [true, true],
  ])
})

it('keeps the focus in the frame when the focused output goes away', async () => {
  render()
  await click('.command-code')
  await click('.command-frame-run')
  await advance(3)
  act(() => {
    sources.at(-1)?.send('run-1', 'first\n')
  })
  await flush()
  act(() => {
    element('.command-output').focus()
  })
  await finish({ exitCode: 0, succeeded: true, timedOut: false })
  const seen: unknown[] = [focused()]
  await press('{Escape}')
  await settle()
  seen.push(frame())

  expect(seen).toEqual(['Show output', null])
})
