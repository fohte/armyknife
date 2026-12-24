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
import { MarkdownMessage } from '#components/markdown-message'
import { useCommandActions } from '#components/use-command-actions'
import { SessionOperationProvider } from '#session-operation-context'

vi.mock('./syntax-highlighter', () => ({
  highlightCode: () => Promise.resolve(null),
}))

let container: HTMLDivElement
let root: Root
let executeBodies: unknown[]
let executions: ((response: Response) => void)[]
let feedback: ReturnType<typeof useOptionalAsyncActionFeedback>

const json = (body: unknown) =>
  new Response(JSON.stringify(body), {
    headers: { 'Content-Type': 'application/json' },
  })

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  // `setTimeout` stays real, for the responses to be read.
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'Date'] })
  executeBodies = []
  executions = []
  stubOutputSources()
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = input instanceof Request ? input.url : String(input)
      if (url.endsWith('/api/shell-commands')) {
        return Promise.resolve(json({ commands: ['echo', 'git'] }))
      }
      if (url.endsWith('/commands/execute')) {
        const body = typeof init?.body === 'string' ? init.body : '{}'
        executeBodies.push(JSON.parse(body) as unknown)
        return Promise.resolve(json({ runId: 'run-2' }))
      }
      if (url.includes('/commands/runs/')) {
        return new Promise<Response>((resolve) => {
          executions.push(resolve)
        })
      }
      return Promise.resolve(json({ cwd: '~/src/example' }))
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

function mount(children: ReactNode) {
  act(() => {
    root.render(
      <SessionOperationProvider>
        <AsyncActionFeedbackProvider>
          <Probe />
          {children}
        </AsyncActionFeedbackProvider>
      </SessionOperationProvider>,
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

async function click(selector: string) {
  const element = document.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Expected ${selector}`)
  await act(async () => userEvent.click(element))
  await flush()
}

const HEREDOC_COMMAND = 'cat <<EOF > sample.txt\nhello\nEOF'
const UNFINISHED_HEREDOC = ['```', '! cat <<EOF > sample.txt', 'hello', '```']

const todoRequiring = (...requiredCommands: string[][]) => ({
  todo: { seq: 1, requiredCommands },
})

it.each([
  {
    name: 'the marked blocks and inline code, also those in details',
    body: [
      '```',
      '! cat <<EOF > sample.txt',
      'hello',
      'EOF',
      '```',
      '',
      '<details>',
      '<summary>Then</summary>',
      '',
      'Run `! echo done`, and check it with `git show HEAD`.',
      '',
      '</details>',
    ].join('\n'),
    buttons: ['.code-block-run-button'],
    command: HEREDOC_COMMAND,
    sent: todoRequiring([HEREDOC_COMMAND], ['echo done']),
  },
  {
    name: 'a code block rather than a command of the explanation',
    body: [
      '```',
      'git push',
      '```',
      '',
      'Check it with `git log -1` first.',
    ].join('\n'),
    buttons: ['.code-block-run-button'],
    command: 'git push',
    sent: todoRequiring(['git push']),
  },
  {
    name: 'inline commands when there is nothing else',
    body: 'Run `git push --tags`, then `echo done`.',
    buttons: ['.command-code', '.command-frame-run'],
    command: 'git push --tags',
    sent: todoRequiring(['git push --tags'], ['echo done']),
  },
  {
    name: 'nothing when a marked block has no button, beside a command of the explanation',
    body: [...UNFINISHED_HEREDOC, '', 'Check it with `git status -s`.'].join(
      '\n',
    ),
    buttons: ['.command-code', '.command-frame-run'],
    command: 'git status -s',
    sent: todoRequiring(),
  },
  {
    name: 'nothing when a marked block has no button, beside one that has',
    body: ['```', '! echo done', '```', '', ...UNFINISHED_HEREDOC].join('\n'),
    buttons: ['.code-block-run-button'],
    command: 'echo done',
    sent: todoRequiring(),
  },
])('requires $name', async ({ body, buttons, command, sent }) => {
  mount(
    <MarkdownMessage sessionId="sample-session" todoSeq={1}>
      {body}
    </MarkdownMessage>,
  )
  await flush()
  for (const button of buttons) await click(button)
  await advance(3)

  expect(executeBodies).toEqual([
    {
      messageText: body,
      commands: [command],
      ...sent,
    },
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

it('retries the command of a to-do that another page started', async () => {
  const todo = { seq: 1, requiredCommands: [['echo done']] }
  mount(
    <RunList
      runs={[
        {
          runId: 'run-1',
          sessionId: 'sample-session',
          sessionTitle: 'Sample session',
          messageText: '`! echo done`',
          commands: ['echo done'],
          startedAt: Date.now(),
          cancelling: false,
          todo,
        },
      ]}
    />,
  )
  await flush()
  executions.shift()?.(
    json({
      status: 'finished',
      exitCode: 1,
      succeeded: false,
      timedOut: false,
    }),
  )
  await flush()
  act(() => {
    const id = feedback?.actions[0]?.id
    if (id !== undefined) feedback?.retry(id)
  })
  await flush()

  expect(executeBodies).toEqual([
    { messageText: '`! echo done`', commands: ['echo done'], todo },
  ])
})
