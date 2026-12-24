import { useCallback, useMemo, useState } from 'react'

import { groupInboxItems, type InboxItem } from '#inbox-items'
import { laterSessionRowsForDisplay } from '#inbox-later-groups'
import {
  type InboxSort,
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
  navigationItems: readonly InboxItem[]
  navigationSessions: readonly Session[]
  navigableRows: readonly SessionNavigationRow[]
}

export function useInboxSort({
  navigationItems,
  navigationSessions,
  navigableRows,
}: UseInboxSortOptions) {
  const [sortState, setSortState] = useState(readInboxSort)
  // The order the Inbox lists its rows in: items, then Later, then Done.
  const sortedNavigationAnchorRows = useMemo(() => {
    const sorted = sortInboxSessionsByCategory(
      navigationSessions,
      sortState.sort,
    )
    return [
      ...groupInboxItems(navigationItems, sortState.sort)
        .flatMap((group) => group.items)
        .map(({ session, key }) => ({ session, groupId: key })),
      ...laterSessionRowsForDisplay(
        sorted.filter((session) => session.category === 'later'),
      ),
      ...sorted
        .filter((session) => session.category === 'done')
        .map((session) => ({ session, groupId: null })),
    ]
  }, [navigationItems, navigationSessions, sortState.sort])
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
    () => Array.from(new Set(sortedNavigableRows.map((row) => row.session))),
    [sortedNavigableRows],
  )
  const setSort = useCallback((sort: InboxSort) => {
    const storageAvailable = writeInboxSort(undefined, sort)
    setSortState({ sort, storageAvailable })
  }, [])

  return {
    sort: sortState.sort,
    storageAvailable: sortState.storageAvailable,
    navigableSessions: sortedNavigableSessions,
    navigationRows: sortedNavigableRows,
    navigationAnchorRows: sortedNavigationAnchorRows,
    setSort,
  }
}
