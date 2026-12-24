import { Result } from 'neverthrow'
import type { Dispatch, SetStateAction } from 'react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { buildBoardProjects } from '#board-model'
import {
  filterInboxSessions,
  formatInboxFilterQuery,
  parseInboxFilterQuery,
} from '#inbox-filter'
import {
  laterSessionGroupIds,
  laterSessionRowsForDisplay,
} from '#inbox-later-groups'
import { isListedInInbox } from '#inbox-sort'
import type { Session } from '#types'
import { useInboxSort } from '#use-inbox-sort'
import { useSavedInboxViews } from '#use-saved-inbox-views'

type UseAppSessionProjectionOptions = {
  optimisticSessions: readonly Session[]
  nowMs: number
  inboxFilterQuery: string
  laterExpanded: boolean
  doneExpanded: boolean
  setError: Dispatch<SetStateAction<string | null>>
}

function groupIdsFromSignature(signature: string) {
  return Result.fromThrowable(
    () => JSON.parse(signature) as unknown,
    (error: unknown) => error,
  )().match(
    (parsed) => {
      const groupIds = new Set<string>()
      if (!Array.isArray(parsed)) return groupIds

      for (const groupId of parsed) {
        if (typeof groupId === 'string') groupIds.add(groupId)
      }
      return groupIds
    },
    () => new Set<string>(),
  )
}

export function useAppSessionProjection({
  optimisticSessions,
  nowMs,
  inboxFilterQuery,
  laterExpanded,
  doneExpanded,
  setError,
}: UseAppSessionProjectionOptions) {
  const [collapsedLaterGroupIds, setCollapsedLaterGroupIds] = useState<
    ReadonlySet<string>
  >(() => new Set())
  const toggleLaterGroup = useCallback((groupId: string) => {
    setCollapsedLaterGroupIds((current) => {
      const next = new Set(current)
      if (next.has(groupId)) {
        next.delete(groupId)
      } else {
        next.add(groupId)
      }
      return next
    })
  }, [])
  const expiredSessionCache = useRef(new WeakMap<Session, Session>())
  const projectedSessions = useMemo(
    () =>
      optimisticSessions.map((session) => {
        const deadlinePassed =
          session.category === 'later' &&
          session.laterUntil !== null &&
          session.laterUntil !== undefined &&
          Date.parse(session.laterUntil) <= Math.max(nowMs, Date.now())
        if (!deadlinePassed) return session
        const cached = expiredSessionCache.current.get(session)
        if (cached !== undefined) return cached
        const projected = {
          ...session,
          category: session.categoryWhenNotLater ?? 'needs_action',
        }
        expiredSessionCache.current.set(session, projected)
        return projected
      }),
    [nowMs, optimisticSessions],
  )
  const todaySessions = useMemo(
    () =>
      projectedSessions.filter(
        (session) => session.isToday === true && session.isEnded !== true,
      ),
    [projectedSessions],
  )
  const inboxSessions = useMemo(
    () => projectedSessions.filter((session) => session.isEnded !== true),
    [projectedSessions],
  )
  const currentLaterGroupIds = useMemo(
    () =>
      new Set(
        inboxSessions
          .filter((session) => session.category === 'later')
          .flatMap(laterSessionGroupIds),
      ),
    [inboxSessions],
  )
  const currentLaterGroupIdSignature = useMemo(
    () => JSON.stringify(Array.from(currentLaterGroupIds).sort()),
    [currentLaterGroupIds],
  )
  useEffect(() => {
    const availableGroupIds = groupIdsFromSignature(
      currentLaterGroupIdSignature,
    )
    setCollapsedLaterGroupIds((current) => {
      if (
        Array.from(current).every((groupId) => availableGroupIds.has(groupId))
      ) {
        return current
      }
      return new Set(
        Array.from(current).filter((groupId) => availableGroupIds.has(groupId)),
      )
    })
  }, [currentLaterGroupIdSignature])
  const orderedSessions = useMemo(
    () => [
      ...inboxSessions.filter((session) => session.category === 'needs_action'),
      ...inboxSessions.filter((session) => session.category === 'later'),
      ...inboxSessions.filter((session) => session.category === 'waiting'),
      ...inboxSessions.filter((session) => session.category === 'in_progress'),
      ...inboxSessions.filter((session) => session.category === 'done'),
    ],
    [inboxSessions],
  )
  const inboxFilters = useMemo(
    () => parseInboxFilterQuery(inboxFilterQuery),
    [inboxFilterQuery],
  )
  const filteredOrderedSessions = useMemo(
    () => filterInboxSessions(orderedSessions, inboxFilters),
    [inboxFilters, orderedSessions],
  )
  const listedSessions = useMemo(
    () => filteredOrderedSessions.filter(isListedInInbox),
    [filteredOrderedSessions],
  )
  const navigationAnchorRows = useMemo(
    () => [
      ...listedSessions
        .filter((session) => session.category !== 'later')
        .map((session) => ({ session, groupId: null })),
      ...laterSessionRowsForDisplay(
        listedSessions.filter((session) => session.category === 'later'),
      ),
    ],
    [listedSessions],
  )
  const navigableRows = useMemo(
    () =>
      navigationAnchorRows.filter(({ session, groupId }) => {
        if (session.category === 'done') return doneExpanded
        if (session.category !== 'later') return true
        return (
          laterExpanded &&
          (groupId === null || !collapsedLaterGroupIds.has(groupId))
        )
      }),
    [collapsedLaterGroupIds, doneExpanded, laterExpanded, navigationAnchorRows],
  )
  const normalizedInboxFilterQuery = formatInboxFilterQuery(inboxFilters)
  const savedViews = useSavedInboxViews(
    inboxSessions,
    normalizedInboxFilterQuery,
    setError,
  )
  // Wider than the listed rows: the open conversation of a working, waiting, or
  // folded Done session can still be closed.
  const closableSessions = useMemo(
    () =>
      filteredOrderedSessions.filter((session) => {
        if (session.category !== 'later') return true
        if (!laterExpanded) return false
        const groupIds = laterSessionGroupIds(session)
        return (
          groupIds.length === 0 ||
          groupIds.some((groupId) => !collapsedLaterGroupIds.has(groupId))
        )
      }),
    [collapsedLaterGroupIds, filteredOrderedSessions, laterExpanded],
  )
  const navigableSessions = useMemo(
    () =>
      closableSessions.filter(
        (session) =>
          isListedInInbox(session) &&
          (session.category !== 'done' || doneExpanded),
      ),
    [closableSessions, doneExpanded],
  )
  const projects = useMemo(
    () => buildBoardProjects(inboxSessions),
    [inboxSessions],
  )
  const needsActionCount = filteredOrderedSessions.filter(
    (session) => session.category === 'needs_action',
  ).length
  const inboxSort = useInboxSort({
    navigationSessions: listedSessions,
    navigableSessions,
    navigableRows,
  })

  return {
    sessionsWithElapsedTime: projectedSessions,
    inboxSessions,
    todaySessions,
    orderedSessions,
    collapsedLaterGroupIds,
    toggleLaterGroup,
    savedViews,
    inboxSort,
    projects,
    needsActionCount,
    closableSessions,
  }
}
