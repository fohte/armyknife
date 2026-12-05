import { useSyncExternalStore } from 'react'

import { getPageClockTime, subscribeToPageClock } from '#page-clock'

const subscribeWithoutClock = () => () => undefined
const getZero = () => 0

export function usePageClockTime(
  precisionMs = 1_000,
  startedAt = 0,
  active = true,
) {
  useSyncExternalStore(
    active ? subscribeToPageClock : subscribeWithoutClock,
    active
      ? () => Math.floor((getPageClockTime() - startedAt) / precisionMs)
      : getZero,
    getZero,
  )
  return active ? getPageClockTime() : 0
}
