import { createContext, useMemo } from 'react'

import type { Session } from '#types'

export const SessionLinkElapsedSecondsContext = createContext<
  ReadonlyMap<string, number>
>(new Map())

export function useSessionElapsedSecondsById(sessions: readonly Session[]) {
  return useMemo(
    () =>
      new Map(
        sessions.map(({ id, elapsedSeconds }) => [id, elapsedSeconds] as const),
      ),
    [sessions],
  )
}
