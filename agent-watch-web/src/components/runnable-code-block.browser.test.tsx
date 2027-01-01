import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { stubOutputSources } from '#command-outputs-fixtures.test'
import { MarkdownMessage } from '#components/markdown-message'
import { useConversationPaneKeyboard } from '#components/use-conversation-pane-keyboard'

vi.mock('./syntax-highlighter', () => ({
  highlightCode: () => Promise.resolve(null),
}))

const MESSAGE = '```sh\necho first\n```'

let container: HTMLDivElement
let root: Root
let requests: string[]
let executions: ((response: Response) => void)[]
let previewResponse: () => Response
let shellCommandResponses: Response[]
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
  // `setTimeout` stays real, for the responses to be read.
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'Date'] })
  requests = []
  executions = []
  shellCommandResponses = []
  previewResponse = () => json({ cwd: '~/src/example' })
  interrupt.mockReset()
  sources = stubOutputSources()
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL) => {
      const url = input instanceof Request ? input.url : String(input)
      requests.push(url.replace('/api/sessions/sample-session/', ''))
      if (url.endsWith('/commands/execute')) {
        return Promise.resolve(json({ runId: 'run-1' }))
      }
      if (url.endsWith('/cancel')) return Promise.resolve(json({}))
      if (url.includes('/commands/runs/')) {
        return new Promise<Response>((resolve) => {
          executions.push(resolve)
        })
      }
      return Promise.resolve(
        url.endsWith('/shell-commands')
          ? (shellCommandResponses.shift() ?? json({}, 500))
          : previewResponse(),
      )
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
    canSendWhenIdle: false,
  })
  return <textarea aria-label="Reply" onKeyDown={onKeyDown} />
}

function render(messages: string[] = [MESSAGE]) {
  act(() => {
    root.render(
      <AsyncActionFeedbackProvider>
        <Probe />
        <ReplyField />
        {messages.map((message, index) => (
          <MarkdownMessage
            key={index}
            sessionId="sample-session"
            onCommandExecuted={() => Promise.resolve(3)}
          >
            {message}
          </MarkdownMessage>
        ))}
      </AsyncActionFeedbackProvider>,
    )
  })
}

const flush = () =>
  act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 20))
  })

const advance = async (seconds: number) => {
  await act(async () => vi.advanceTimersByTimeAsync(seconds * 1_000))
  await flush()
}

const toolbar = () =>
  container.querySelector('.syntax-code-block-toolbar')?.textContent

function click(selector: string) {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Expected ${selector}`)
  act(() => {
    element.click()
  })
}

async function finish(result: object) {
  const resolve = executions.shift()
  if (resolve === undefined) throw new Error('Expected an execution')
  resolve(json({ status: 'finished', ...result }))
  await flush()
}

const pressEscape = (init: KeyboardEventInit = {}) => {
  act(() => {
    container.querySelector('textarea')?.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
        ...init,
      }),
    )
  })
}

it('counts down, runs, keeps the result after leaving, and runs again', async () => {
  const seen: unknown[] = []
  render()
  seen.push(toolbar())
  click('.code-block-run-button')
  seen.push(toolbar(), document.activeElement?.textContent)
  await flush()
  seen.push(toolbar())
  await advance(1)
  render([MESSAGE, 'A newer message.'])
  seen.push(toolbar(), [...requests])
  await advance(2)
  await advance(84)
  seen.push(toolbar())
  await finish({ exitCode: 0, succeeded: true, timedOut: false })
  render([])
  render()
  seen.push(toolbar())
  click('button.code-block-result')
  seen.push(feedback?.pendingCommandOutputActionIds)
  click('.code-block-run-button')
  await advance(3)
  await finish({ exitCode: 1, succeeded: false, timedOut: false })
  seen.push(toolbar(), requests)

  expect(seen).toEqual([
    'shRunCopy',
    'Runs in 3 sCancel',
    'Cancel',
    'in ~/src/exampleRuns in 3 sCancel',
    'in ~/src/exampleRuns in 2 sCancel',
    ['commands/preview'],
    'shRunning 1:24CancelCopy',
    'shRanRunCopy',
    [0],
    'shExit 1RunCopy',
    [
      'commands/preview',
      'commands/execute',
      'commands/runs/run-1',
      'commands/preview',
      'commands/execute',
      'commands/runs/run-1',
    ],
  ])
})

it('does not run a canceled command', async () => {
  render()
  click('.code-block-run-button')
  await advance(1)
  click('.code-block-cancel-button')
  const focused = document.activeElement?.textContent
  await advance(5)

  const seen: unknown[] = []
  seen.push(toolbar(), focused, requests)

  expect(seen).toEqual(['shRunCopy', 'Run', ['commands/preview']])
})

it.each([
  { name: 'while composing', init: { isComposing: true } },
  { name: 'that confirms a composition', init: { keyCode: 229 } },
])('keeps counting on an Escape $name', ({ init }) => {
  render()
  click('.code-block-run-button')
  pressEscape(init)

  expect(toolbar()).toEqual('Runs in 3 sCancel')
})

it('cancels with Escape in the reply field without stopping the turn', async () => {
  render()
  click('.code-block-run-button')
  act(() => {
    container.querySelector('textarea')?.focus()
  })
  pressEscape()
  const whileCounting = interrupt.mock.calls.length
  await advance(5)
  pressEscape()

  const seen: unknown[] = []
  seen.push(toolbar(), whileCounting, interrupt.mock.calls.length, requests)

  expect(seen).toEqual(['shRunCopy', 0, 1, ['commands/preview']])
})

it('does not run a command whose preview failed, and reports the error', async () => {
  previewResponse = () => json({ error: 'session has ended' }, 409)
  render()
  click('.code-block-run-button')
  await flush()
  await advance(5)

  const seen: unknown[] = []
  seen.push(
    toolbar(),
    feedback?.actions.map(({ status, error, retryable }) => [
      status,
      error,
      retryable,
    ]),
    requests,
  )

  expect(seen).toEqual([
    'shRunCopy',
    [['commandFailed', 'session has ended', false]],
    ['commands/preview'],
  ])
})

it('does not run the command of a block that is gone while counting', async () => {
  render()
  click('.code-block-run-button')
  await advance(1)
  render([])
  await advance(5)

  expect(requests).toEqual(['commands/preview'])
})

it('counts the running time of a retried run from the retry', async () => {
  render()
  click('.code-block-run-button')
  await advance(3)
  await finish({ exitCode: 1, succeeded: false, timedOut: false })
  await advance(60)
  act(() => {
    feedback?.retry(0)
  })
  await flush()

  expect(toolbar()).toEqual('shRunning 0:00CancelCopy')
})

it('cancels a running command and keeps the focus on the toolbar', async () => {
  const focused = () => document.activeElement?.textContent
  render()
  click('.code-block-run-button')
  await advance(3)
  const seen: unknown[] = [toolbar(), focused()]
  act(() => {
    container.querySelector<HTMLElement>('.code-block-stop-button')?.focus()
  })
  click('.code-block-stop-button')
  await flush()
  seen.push(toolbar(), focused())
  await finish({ status: 'cancelled' })
  seen.push(toolbar())
  click('button.code-block-result')
  seen.push(feedback?.pendingCommandOutputActionIds, requests)

  expect(seen).toEqual([
    'shRunning 0:00CancelCopy',
    'Copy',
    'shCancelling…Copy',
    'Copy',
    'shCancelledRunCopy',
    [0],
    [
      'commands/preview',
      'commands/execute',
      'commands/runs/run-1',
      'commands/runs/run-1/cancel',
    ],
  ])
})

it('keeps a command running when Escape is pressed', async () => {
  render()
  click('.code-block-run-button')
  await advance(3)
  pressEscape()
  act(() => {
    container
      .querySelector('.code-block-stop-button')
      ?.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
      )
  })
  await flush()

  const snapshot = () => ({ toolbar: toolbar(), requests })
  expect(snapshot()).toEqual({
    toolbar: 'shRunning 0:00CancelCopy',
    requests: ['commands/preview', 'commands/execute', 'commands/runs/run-1'],
  })
})

it('leaves the focus moved elsewhere while counting when the count ends', async () => {
  render()
  click('.code-block-run-button')
  act(() => {
    container.querySelector('textarea')?.focus()
  })
  await advance(3)

  expect(document.activeElement?.getAttribute('aria-label')).toEqual('Reply')
})

// The list of commands is kept for the page, so only this test can read it.
it('reads the list of commands again after a failure, then keeps it', async () => {
  const message = '```\necho first\n```'
  shellCommandResponses = [json({}, 500), json({ commands: ['echo'] })]
  const seen: unknown[] = []
  for (let shown = 0; shown < 3; shown += 1) {
    render([message])
    await flush()
    seen.push(toolbar())
    render([])
  }
  seen.push(requests)

  expect(seen).toEqual([
    'textCopy',
    'textRunCopy',
    'textRunCopy',
    ['/api/shell-commands', '/api/shell-commands'],
  ])
})

const output = () =>
  container.querySelector('.command-output')?.textContent ?? null

async function print(text: string) {
  act(() => {
    sources.at(-1)?.send('run-1', text)
  })
  await flush()
}

it('shows the output of a running command until it ends, also while cancelling', async () => {
  render()
  click('.code-block-run-button')
  await advance(3)
  const seen: unknown[] = [output()]
  await print('first\n')
  seen.push(output())
  await print('first\nsecond\n')
  seen.push(output())
  click('.code-block-stop-button')
  await flush()
  seen.push(toolbar(), output())
  act(() => {
    container.querySelector<HTMLElement>('.command-output')?.focus()
  })
  await finish({ status: 'cancelled' })
  seen.push(
    document.activeElement?.closest('.syntax-code-block-toolbar') !== null,
    output(),
    sources.map(({ url, closed }) => ({ url, closed })),
  )

  expect(seen).toEqual([
    null,
    'first\n',
    'first\nsecond\n',
    'shCancelling…Copy',
    'first\nsecond\n',
    true,
    null,
    [
      {
        url: '/api/sessions/sample-session/commands/output/events',
        closed: true,
      },
    ],
  ])
})

it('follows the end of the output until it is scrolled up', async () => {
  const lines = (count: number) =>
    Array.from(
      { length: count },
      (_, index) => `line ${index.toString()}\n`,
    ).join('')
  render()
  click('.code-block-run-button')
  await advance(3)
  await print(lines(40))
  const frame = container.querySelector<HTMLElement>('.command-output')
  if (frame === null) throw new Error('Expected the output')
  const atEnd = () =>
    frame.scrollHeight - frame.scrollTop - frame.clientHeight <= 1
  const scrollTo = async (top: number) => {
    const scrolled = new Promise((resolve) => {
      frame.addEventListener('scroll', resolve, { once: true })
    })
    await act(async () => {
      frame.scrollTop = top
      await scrolled
    })
  }
  frame.focus()
  const seen: unknown[] = [document.activeElement === frame, atEnd()]
  await scrollTo(0)
  await print(lines(41))
  seen.push(frame.scrollTop)
  await scrollTo(frame.scrollHeight)
  await print(lines(42))
  seen.push(atEnd())

  expect(seen).toEqual([true, true, 0, true])
})
