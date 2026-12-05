import type { Dispatch, SetStateAction } from 'react'
import { useCallback, useEffect, useMemo, useState } from 'react'

import { orderLaterSessionsForDisplay } from '#inbox-later-groups'
import {
  type InboxSort,
  isSelectedSessionBeyondVisibleInProgress,
  isSelectedSessionBeyondVisibleWaiting,
  readInboxSort,
  sortInboxSessionsByCategory,
  writeInboxSort,
} from '#inbox-sort'
import type { Session } from '#types'

type UseInboxSortOptions = {
  orderedSessions: readonly Session[]
  navigableSessions: readonly Session[]
  filteredOrderedSessions: readonly Session[]
  selectedId: string | null
  setShowAllInProgress: Dispatch<SetStateAction<boolean>>
  setShowAllWaiting: Dispatch<SetStateAction<boolean>>
}

export function useInboxSort({
  orderedSessions,
  navigableSessions,
  filteredOrderedSessions,
  selectedId,
  setShowAllInProgress,
  setShowAllWaiting,
}: UseInboxSortOptions) {
  const [sortState, setSortState] = useState(readInboxSort)
  const orderSessionsForNavigation = useCallback(
    (sessions: readonly Session[]) => {
      const sorted = sortInboxSessionsByCategory(sessions, sortState.sort)
      const later = sorted.filter((session) => session.category === 'later')
      const ordered: Session[] = []
      let laterInserted = false
      for (const session of sorted) {
        if (session.category === 'later') {
          if (!laterInserted) {
            ordered.push(...orderLaterSessionsForDisplay(later))
            laterInserted = true
          }
          continue
        }
        ordered.push(session)
      }
      return ordered
    },
    [sortState.sort],
  )
  const sortedNavigableSessions = useMemo(
    () => orderSessionsForNavigation(navigableSessions),
    [navigableSessions, orderSessionsForNavigation],
  )
  const navigationAnchorSessions = useMemo(
    () => orderSessionsForNavigation(filteredOrderedSessions),
    [filteredOrderedSessions, orderSessionsForNavigation],
  )
  const setSort = useCallback((sort: InboxSort) => {
    const storageAvailable = writeInboxSort(undefined, sort)
    setSortState({ sort, storageAvailable })
  }, [])

  useEffect(() => {
    if (
      isSelectedSessionBeyondVisibleInProgress(
        orderedSessions,
        selectedId,
        sortState.sort,
      )
    ) {
      setShowAllInProgress(true)
    }
    if (
      isSelectedSessionBeyondVisibleWaiting(
        orderedSessions,
        selectedId,
        sortState.sort,
      )
    ) {
      setShowAllWaiting(true)
    }
  }, [
    orderedSessions,
    selectedId,
    setShowAllInProgress,
    setShowAllWaiting,
    sortState.sort,
  ])

  return {
    sort: sortState.sort,
    storageAvailable: sortState.storageAvailable,
    navigableSessions: sortedNavigableSessions,
    navigationAnchorSessions,
    setSort,
  }
}
