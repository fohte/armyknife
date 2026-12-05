import type { Dispatch, SetStateAction } from 'react'
import { useCallback, useEffect, useMemo, useState } from 'react'

import {
  laterSessionRowsForDisplay,
  orderLaterSessionsForDisplay,
} from '#inbox-later-groups'
import {
  type InboxSort,
  isSelectedSessionBeyondVisibleInProgress,
  isSelectedSessionBeyondVisibleWaiting,
  readInboxSort,
  sortInboxSessionsByCategory,
  writeInboxSort,
} from '#inbox-sort'
import {
  type SessionNavigationRow,
  sessionNavigationRowKey,
} from '#session-navigation'
import type { Session } from '#types'

type UseInboxSortOptions = {
  orderedSessions: readonly Session[]
  navigableSessions: readonly Session[]
  navigableRows: readonly SessionNavigationRow[]
  navigationAnchorRows: readonly SessionNavigationRow[]
  selectedId: string | null
  setShowAllInProgress: Dispatch<SetStateAction<boolean>>
  setShowAllWaiting: Dispatch<SetStateAction<boolean>>
}

export function useInboxSort({
  orderedSessions,
  navigableSessions,
  navigableRows,
  navigationAnchorRows,
  selectedId,
  setShowAllInProgress,
  setShowAllWaiting,
}: UseInboxSortOptions) {
  const [sortState, setSortState] = useState(readInboxSort)
  const orderNavigationRows = useCallback(
    (rows: readonly SessionNavigationRow[]) => {
      const sessionsById = new Map<string, Session>()
      for (const { session } of rows) {
        sessionsById.set(session.id, session)
      }
      const sorted = sortInboxSessionsByCategory(
        Array.from(sessionsById.values()),
        sortState.sort,
      )
      const later = laterSessionRowsForDisplay(
        sorted.filter((session) => session.category === 'later'),
      )
      const ordered: SessionNavigationRow[] = []
      let laterInserted = false
      for (const session of sorted) {
        if (session.category === 'later') {
          if (!laterInserted) {
            ordered.push(...later)
            laterInserted = true
          }
          continue
        }
        ordered.push({ session, groupId: null })
      }
      return ordered
    },
    [sortState.sort],
  )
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
  const sortedNavigationAnchorRows = useMemo(
    () => orderNavigationRows(navigationAnchorRows),
    [navigationAnchorRows, orderNavigationRows],
  )
  const navigableRowKeys = useMemo(
    () => new Set(navigableRows.map(sessionNavigationRowKey)),
    [navigableRows],
  )
  const sortedNavigableRows = useMemo(
    () =>
      sortedNavigationAnchorRows.filter((row) =>
        navigableRowKeys.has(sessionNavigationRowKey(row)),
      ),
    [navigableRowKeys, sortedNavigationAnchorRows],
  )
  const sortedNavigableSessions = useMemo(
    () => orderSessionsForNavigation(navigableSessions),
    [navigableSessions, orderSessionsForNavigation],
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
    navigationRows: sortedNavigableRows,
    navigationAnchorRows: sortedNavigationAnchorRows,
    setSort,
  }
}
