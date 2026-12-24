import { afterEach, expect, it, vi } from 'vitest'

import { commandOutput, watchCommandOutputs } from '#command-outputs'
import { stubOutputSources } from '#command-outputs-fixtures.test'

afterEach(() => {
  vi.unstubAllGlobals()
})

it('shares one connection for a session, and closes it when the last one leaves', () => {
  const sources = stubOutputSources()
  const connections = () => sources.map(({ url, closed }) => ({ url, closed }))
  const heard: string[] = []
  const unwatchFirst = watchCommandOutputs('sample-session', () => {
    heard.push('first')
  })
  const unwatchSecond = watchCommandOutputs('sample-session', () => {
    heard.push('second')
  })
  sources[0]?.send('run-1', 'one\n')
  unwatchFirst()
  sources[0]?.send('run-2', 'two\n')
  const seen: unknown[] = [
    [...heard],
    commandOutput('sample-session', 'run-1'),
    commandOutput('sample-session', 'run-2'),
    connections(),
  ]
  unwatchSecond()
  seen.push(connections(), commandOutput('sample-session', 'run-1'))

  const url = '/api/sessions/sample-session/commands/output/events'
  expect(seen).toEqual([
    ['first', 'second', 'second'],
    'one\n',
    'two\n',
    [{ url, closed: false }],
    [{ url, closed: true }],
    '',
  ])
})

it.each([
  { name: 'is not JSON', data: 'not json' },
  { name: 'has no object', data: 'null' },
  { name: 'has no run ID', data: '{"output":"two\\n"}' },
  { name: 'has no output', data: '{"runId":"run-1"}' },
])('keeps the output on a message that $name', ({ data }) => {
  const sources = stubOutputSources()
  const unwatch = watchCommandOutputs('sample-session', () => undefined)
  sources[0]?.send('run-1', 'one\n')
  sources[0]?.receive(data)
  const output = commandOutput('sample-session', 'run-1')
  unwatch()

  expect(output).toEqual('one\n')
})
