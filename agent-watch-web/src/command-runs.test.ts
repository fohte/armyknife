import { err, ok, type Result } from 'neverthrow'
import { afterEach, expect, it, vi } from 'vitest'

import { executeCommands, followCommandRun } from '#command-execution'
import { createCommandRunTracker, type RunningCommand } from '#command-runs'
import type { SessionOperationError } from '#session-operations'

afterEach(() => {
  vi.unstubAllGlobals()
})

const execution = { exitCode: 0, succeeded: true, timedOut: false }

const request = {
  sessionId: 'sample-session',
  messageText: 'Run `! printf safe`.',
  commands: ['printf safe'],
}

const runningCommand: RunningCommand = {
  ...request,
  runId: 'run-1',
  sessionTitle: 'Sample session',
  startedAt: 1_000,
  cancelling: false,
}

function harness() {
  const tracker = createCommandRunTracker()
  const followed: string[] = []
  const follow = (run: RunningCommand) => {
    followed.push(run.runId)
  }
  const replies: ((response: Response) => void)[] = []
  let requestCount = 0
  vi.stubGlobal('fetch', () => {
    requestCount += 1
    return new Promise<Response>((resolve) => {
      replies.push(resolve)
    })
  })
  let answerPost: (
    result: Result<unknown, SessionOperationError>,
  ) => void = () => {}

  const steps = {
    posted: () => {
      answerPost(ok({ runId: 'run-1' }))
    },
    refused: () => {
      answerPost(err(new Error('this command is already running')))
    },
    listed: () => {
      tracker.receive([runningCommand], follow)
    },
    unlisted: () => {
      tracker.receive([], follow)
    },
    running: () => reply({ status: 'running' }),
    finished: () => reply({ status: 'finished', ...execution }),
  }

  async function reply(body: object) {
    await vi.waitFor(() => {
      expect(replies).toHaveLength(1)
    })
    replies.shift()?.(Response.json(body))
  }

  return {
    tracker,
    followed,
    requestCount: () => requestCount,
    run: () =>
      new Promise<Result<unknown, SessionOperationError>>((resolve) => {
        answerPost = resolve
      }),
    play: async (names: readonly (keyof typeof steps)[]) => {
      for (const name of names) {
        await steps[name]()
        await new Promise((resolve) => setTimeout(resolve, 0))
      }
    },
  }
}

it.each<{
  name: string
  steps: Parameters<ReturnType<typeof harness>['play']>[0]
  requestCount: number
}>([
  {
    name: 'the list arrives before the answer to the start',
    steps: ['listed', 'posted', 'running', 'unlisted', 'finished'],
    requestCount: 2,
  },
  {
    name: 'the list arrives after the answer to the start',
    steps: ['posted', 'listed', 'running', 'unlisted', 'finished'],
    requestCount: 2,
  },
  {
    name: 'the list arrives after the run state',
    steps: ['posted', 'running', 'listed', 'unlisted', 'finished'],
    requestCount: 2,
  },
  {
    name: 'the run ends before the answer to the start',
    steps: ['listed', 'unlisted', 'posted', 'finished'],
    requestCount: 1,
  },
  {
    name: 'a late list still has the run after it ended',
    steps: ['posted', 'finished', 'listed', 'unlisted'],
    requestCount: 1,
  },
  {
    name: 'a list from before the start arrives after the answer to it',
    steps: [
      'posted',
      'unlisted',
      'running',
      'running',
      'listed',
      'unlisted',
      'finished',
    ],
    requestCount: 3,
  },
])(
  'keeps one record of its own run when $name',
  async ({ steps, requestCount }) => {
    const page = harness()
    const result = executeCommands(page.run, page.tracker, request).match(
      (value) => value,
      (error) => error.message,
    )

    await page.play(steps)

    const seen: unknown[] = [await result]
    seen.push(page.followed, page.requestCount())
    expect(seen).toEqual([execution, [], requestCount])
  },
)

it('follows the listed run of the same commands when the start is refused', async () => {
  const page = harness()
  const result = executeCommands(page.run, page.tracker, request).match(
    (value) => value,
    (error) => error.message,
  )

  await page.play(['listed', 'refused', 'listed'])

  const seen: unknown[] = [await result]
  seen.push(page.followed)
  expect(seen).toEqual(['this command is already running', ['run-1']])
})

it('follows a run started elsewhere once, and asks for its result only when it ends', async () => {
  const page = harness()
  await page.play(['listed', 'listed'])
  const result = followCommandRun(
    page.tracker,
    request.sessionId,
    'run-1',
  ).match(
    (value) => value,
    (error) => error.message,
  )
  await page.play(['listed'])
  const requestsWhileRunning = page.requestCount()

  await page.play(['unlisted', 'finished', 'listed'])

  const seen: unknown[] = [await result]
  seen.push(page.followed, requestsWhileRunning, page.requestCount())
  expect(seen).toEqual([execution, ['run-1'], 0, 1])
})

it('tells the latest run of commands, also after it leaves the list', () => {
  const tracker = createCommandRunTracker()
  const seen: unknown[] = []
  const unsubscribe = tracker.subscribe(() => {
    seen.push(tracker.runId(request))
  })
  tracker.receive([runningCommand], () => undefined)
  tracker.receive([], () => undefined)
  const begun = tracker.begin(request)
  seen.push(tracker.runId(request))
  begun('run-2')
  unsubscribe()
  tracker.receive([runningCommand], () => undefined)

  expect(seen).toEqual(['run-1', 'run-1', undefined, 'run-2'])
})

it.each([
  {
    name: 'was listed before it',
    before: [[runningCommand]],
    after: [],
    // Told as soon as the start is refused.
    expected: ['run-1', 'run-1'],
  },
  {
    name: 'was listed during it, and has ended',
    before: [],
    after: [[runningCommand], []],
    expected: ['run-1'],
  },
])(
  'tells the run that $name when a start is refused',
  ({ before, after, expected }) => {
    const tracker = createCommandRunTracker()
    for (const runs of before) tracker.receive(runs, () => undefined)
    const begun = tracker.begin(request)
    for (const runs of after) tracker.receive(runs, () => undefined)
    const seen: unknown[] = []
    tracker.subscribe(() => {
      seen.push(tracker.runId(request))
    })
    begun(null)
    seen.push(tracker.runId(request))

    expect(seen).toEqual(expected)
  },
)
