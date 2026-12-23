import { useSyncExternalStore } from 'react'

import { getElapsedOffsetSeconds, subscribeToPageClock } from '#page-clock'

const subscribeWithoutAnchor = () => () => undefined
const getZeroOffsetSeconds = () => 0

export function useLiveElapsedOffsetSeconds(startedAt: number | null) {
  return useSyncExternalStore(
    startedAt === null ? subscribeWithoutAnchor : subscribeToPageClock,
    startedAt === null
      ? getZeroOffsetSeconds
      : () => getElapsedOffsetSeconds(startedAt),
    getZeroOffsetSeconds,
  )
}
