// A file of its own, as the list of shell commands is read once for the page.
import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import { stubOutputSources } from '#command-outputs-fixtures.test'
import { MarkdownMessage } from '#components/markdown-message'

vi.mock('./syntax-highlighter', () => ({
  highlightCode: () => Promise.resolve(null),
}))

let container: HTMLDivElement
let root: Root
let executeBodies: unknown[]
let shellCommandResponses: Response[]

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  // `setTimeout` stays real, for the responses to be read.
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'Date'] })
  executeBodies = []
  shellCommandResponses = [json({}, 500), json({ commands: ['git'] })]
  stubOutputSources()
  vi.stubGlobal(
    'fetch',
    vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = input instanceof Request ? input.url : String(input)
      if (url.endsWith('/api/shell-commands')) {
        return Promise.resolve(shellCommandResponses.shift() ?? json({}, 500))
      }
      if (url.endsWith('/commands/execute')) {
        const body = typeof init?.body === 'string' ? init.body : '{}'
        executeBodies.push(JSON.parse(body) as unknown)
        return Promise.resolve(json({ runId: 'run-1' }))
      }
      if (url.includes('/commands/runs/')) {
        return Promise.resolve(
          json({
            status: 'finished',
            exitCode: 0,
            succeeded: true,
            timedOut: false,
          }),
        )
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

const flush = () =>
  act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 20))
  })

const BODY = [
  '```sh',
  'git fetch',
  '```',
  '',
  '<details>',
  '<summary>Then</summary>',
  '',
  '```',
  'git push',
  '```',
  '',
  '</details>',
].join('\n')

async function showAndRun(key: string) {
  act(() => {
    root.render(
      <AsyncActionFeedbackProvider>
        <MarkdownMessage key={key} sessionId="sample-session" todoSeq={1}>
          {BODY}
        </MarkdownMessage>
      </AsyncActionFeedbackProvider>,
    )
  })
  await flush()
  const button = container.querySelector<HTMLElement>('.code-block-run-button')
  if (button === null) throw new Error('Expected a Run button')
  await act(async () => userEvent.click(button))
  await act(async () => vi.advanceTimersByTimeAsync(3_000))
  await flush()
}

it('requires no commands of a to-do until the list of shell commands is read', async () => {
  await showAndRun('list not read')
  await showAndRun('list read')

  const request = { messageText: BODY, commands: ['git fetch'] }
  expect(executeBodies).toEqual([
    { ...request, todo: { seq: 1, requiredCommands: [] } },
    {
      ...request,
      todo: { seq: 1, requiredCommands: [['git fetch'], ['git push']] },
    },
  ])
})
