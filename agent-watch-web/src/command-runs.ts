/**
 * The to-do a run was started from. It is completed once all of
 * `requiredCommands` have succeeded, and never when there are none.
 */
export type TodoTarget = {
  seq: number
  requiredCommands: string[][]
}

export function isTodoTarget(value: unknown): value is TodoTarget {
  return (
    typeof value === 'object' &&
    value !== null &&
    'seq' in value &&
    typeof value.seq === 'number' &&
    'requiredCommands' in value &&
    Array.isArray(value.requiredCommands) &&
    value.requiredCommands.every(
      (commands: unknown) =>
        Array.isArray(commands) &&
        commands.every((command) => typeof command === 'string'),
    )
  )
}

export type RunningCommand = {
  runId: string
  sessionId: string
  sessionTitle: string
  messageText: string
  commands: string[]
  startedAt: number
  cancelling: boolean
  todo?: TodoTarget
}

export type CommandStart = {
  sessionId: string
  messageText: string
  commands: readonly string[]
}

// The server runs only one of these at a time.
const startKey = ({ sessionId, messageText, commands }: CommandStart) =>
  JSON.stringify([sessionId, messageText, commands])

export function isRunningCommands(value: unknown): value is RunningCommand[] {
  return (
    Array.isArray(value) &&
    value.every(
      (run: unknown) =>
        typeof run === 'object' &&
        run !== null &&
        'runId' in run &&
        typeof run.runId === 'string' &&
        'sessionId' in run &&
        typeof run.sessionId === 'string' &&
        'sessionTitle' in run &&
        typeof run.sessionTitle === 'string' &&
        'messageText' in run &&
        typeof run.messageText === 'string' &&
        'commands' in run &&
        Array.isArray(run.commands) &&
        run.commands.every((command) => typeof command === 'string') &&
        'startedAt' in run &&
        typeof run.startedAt === 'number' &&
        'cancelling' in run &&
        typeof run.cancelling === 'boolean' &&
        (!('todo' in run) || isTodoTarget(run.todo)),
    )
  )
}

/**
 * Matches the running commands the server lists with the runs this page
 * follows. The lists and the HTTP responses arrive in any order.
 */
export function createCommandRunTracker() {
  let listed: readonly RunningCommand[] = []
  let receivedListCount = 0
  let follow: ((run: RunningCommand) => void) | null = null
  // Kept after the runs end, so that a late list does not bring them back.
  const followed = new Set<string>()
  // The latest run of each commands, kept after it leaves the list.
  const runIds = new Map<string, string>()
  const starting: string[] = []
  const waiting = new Set<() => void>()

  const followNewRuns = () => {
    for (const run of listed) {
      if (follow === null) return
      if (followed.has(run.runId) || starting.includes(startKey(run))) continue
      followed.add(run.runId)
      follow(run)
    }
  }

  return {
    receive(
      runs: readonly RunningCommand[],
      onNewRun: (run: RunningCommand) => void,
    ) {
      listed = runs
      receivedListCount += 1
      for (const run of runs) runIds.set(startKey(run), run.runId)
      follow = onNewRun
      for (const check of waiting) check()
      followNewRuns()
    },
    // Until the returned function gets the run ID, a listed run of the same
    // commands may be this one.
    begin(start: CommandStart) {
      const key = startKey(start)
      starting.push(key)
      runIds.delete(key)
      return (runId: string | null) => {
        starting.splice(starting.indexOf(key), 1)
        if (runId !== null) {
          followed.add(runId)
          runIds.set(key, runId)
          for (const check of waiting) check()
        } else if (!runIds.has(key)) {
          // The start returned no run ID, so a listed run of the same
          // commands is the one shown.
          const run = listed.find((candidate) => startKey(candidate) === key)
          if (run !== undefined) {
            runIds.set(key, run.runId)
            for (const check of waiting) check()
          }
        }
        followNewRuns()
      }
    },
    // Resolves once the latest list is newer than `after` and lacks the run,
    // with the number of that list.
    unlisted(runId: string, after: number): Promise<number> {
      return new Promise((resolve) => {
        const check = () => {
          if (receivedListCount <= after) return
          if (listed.some((run) => run.runId === runId)) return
          waiting.delete(check)
          resolve(receivedListCount)
        }
        waiting.add(check)
        check()
      })
    },
    runId(start: CommandStart) {
      return runIds.get(startKey(start))
    },
    // Calls `listener` when a list arrives or a start ends with a run. `begin`
    // forgets the previous run without calling it.
    subscribe(listener: () => void) {
      waiting.add(listener)
      return () => {
        waiting.delete(listener)
      }
    },
    // Calls `listener` with the run now and on every later list that has it,
    // until the returned function is called.
    watch(runId: string, listener: (run: RunningCommand) => void) {
      const check = () => {
        const run = listed.find((candidate) => candidate.runId === runId)
        if (run !== undefined) listener(run)
      }
      waiting.add(check)
      check()
      return () => {
        waiting.delete(check)
      }
    },
  }
}

export type CommandRunTracker = ReturnType<typeof createCommandRunTracker>
