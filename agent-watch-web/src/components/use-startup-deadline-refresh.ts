import { useEffect } from 'react'

const STARTUP_TIMEOUT_MS = 20_000
const DEADLINE_GRACE_MS = 1_000

function startupDeadlineRefreshDelay(startupAt: string, now = Date.now()) {
  const deadline = Date.parse(startupAt) + STARTUP_TIMEOUT_MS
  if (Number.isNaN(deadline)) return null
  return (
    Math.min(STARTUP_TIMEOUT_MS, Math.max(0, deadline - now)) +
    DEADLINE_GRACE_MS
  )
}

export function useStartupDeadlineRefresh({
  startup,
  startupAt,
  refreshActions,
}: {
  startup: 'pending' | 'stuck' | undefined
  startupAt: string | undefined
  refreshActions: () => Promise<boolean>
}) {
  useEffect(() => {
    if (startup !== 'pending' || startupAt === undefined) return
    const delay = startupDeadlineRefreshDelay(startupAt)
    if (delay === null) return
    // A refresh may return false when superseded, so it cannot trigger a retry.
    const timeout = window.setTimeout(() => {
      void refreshActions()
    }, delay)
    return () => {
      window.clearTimeout(timeout)
    }
  }, [refreshActions, startup, startupAt])
}
