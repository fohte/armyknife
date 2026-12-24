import { useCallback, useSyncExternalStore } from 'react'

import { commandOutput, watchCommandOutputs } from '#command-outputs'
import type { CommandRunTracker, CommandStart } from '#command-runs'

// Rendering on the server has no connection to show the output of.
const noOutput = () => ''

/** The output so far of these commands, followed while `shown`. */
export function useCommandOutput(
  tracker: CommandRunTracker | undefined,
  start: CommandStart,
  shown: boolean,
) {
  const { sessionId } = start
  const subscribe = useCallback(
    (onChange: () => void) => {
      if (!shown) return () => undefined
      const unsubscribe = tracker?.subscribe(onChange)
      const unwatch = watchCommandOutputs(sessionId, onChange)
      return () => {
        unsubscribe?.()
        unwatch()
      }
    },
    [shown, tracker, sessionId],
  )
  return useSyncExternalStore(
    subscribe,
    () => {
      const runId = shown ? tracker?.runId(start) : undefined
      return runId === undefined ? '' : commandOutput(sessionId, runId)
    },
    noOutput,
  )
}
