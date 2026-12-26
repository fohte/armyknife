import { useCallback, useEffect, useRef, useState } from 'react'

import { requestJson } from '#components/conversation-requests'
import type { PaneSnapshotData } from '#components/pane-snapshot'

function isPaneSnapshot(value: unknown): value is PaneSnapshotData {
  return (
    typeof value === 'object' &&
    value !== null &&
    'content' in value &&
    typeof value.content === 'string' &&
    'capturedAt' in value &&
    typeof value.capturedAt === 'string' &&
    (!('location' in value) || typeof value.location === 'string')
  )
}

export function usePaneSnapshot({
  sessionId,
  enabled,
  refreshKey,
}: {
  sessionId: string
  enabled: boolean
  refreshKey: number | string
}) {
  const [snapshot, setSnapshot] = useState<PaneSnapshotData | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const requestGeneration = useRef(0)
  const currentSessionId = useRef(sessionId)
  currentSessionId.current = sessionId

  const refresh = useCallback(async () => {
    const generation = requestGeneration.current + 1
    requestGeneration.current = generation
    setLoading(true)
    setError(null)
    const result = await requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/pane`,
      isPaneSnapshot,
    )
    if (
      requestGeneration.current !== generation ||
      currentSessionId.current !== sessionId
    ) {
      return
    }
    if (result.isOk()) {
      setSnapshot(result.value)
    } else {
      setError(result.error.message)
    }
    setLoading(false)
  }, [sessionId])

  useEffect(() => {
    if (enabled) void refresh()
  }, [enabled, refresh, refreshKey])

  useEffect(
    () => () => {
      requestGeneration.current += 1
    },
    [sessionId],
  )

  return { snapshot, loading, error, refresh }
}
