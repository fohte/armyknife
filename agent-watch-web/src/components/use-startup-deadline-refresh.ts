import { useEffect } from 'react'

const STARTUP_TIMEOUT_MS = 20_000
const DEADLINE_GRACE_MS = 1_000
const REFRESH_RETRY_DELAYS_MS = [1_000, 2_000]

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
    let timeout: number | undefined
    let retryIndex = 0
    let cancelled = false
    const refresh = async () => {
      const refreshed = await refreshActions()
      if (
        refreshed ||
        cancelled ||
        retryIndex >= REFRESH_RETRY_DELAYS_MS.length
      ) {
        return
      }
      const retryDelay = REFRESH_RETRY_DELAYS_MS[retryIndex]
      retryIndex += 1
      timeout = window.setTimeout(() => {
        void refresh()
      }, retryDelay)
    }
    timeout = window.setTimeout(() => {
      void refresh()
    }, delay)
    return () => {
      cancelled = true
      if (timeout !== undefined) window.clearTimeout(timeout)
    }
  }, [refreshActions, startup, startupAt])
}
