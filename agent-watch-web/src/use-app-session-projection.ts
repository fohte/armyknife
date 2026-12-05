import { Result } from 'neverthrow'
import type { Dispatch, SetStateAction } from 'react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { buildBoardProjects, buildWorkTypeNavGroups } from '#board-model'
import {
  filterInboxSessions,
  formatInboxFilterQuery,
  parseInboxFilterQuery,
} from '#inbox-filter'
import {
  laterSessionGroupIds,
  laterSessionRowsForDisplay,
} from '#inbox-later-groups'
import type { SessionHistoryState } from '#session-history'
import type { Session } from '#types'
import { useInboxSort } from '#use-inbox-sort'
import { useSavedInboxViews } from '#use-saved-inbox-views'

type UseAppSessionProjectionOptions = {
  optimisticSessions: readonly Session[]
  elapsedStartedAtForSession: (sessionId: string) => number | null
  nowMs: number
  inboxFilterQuery: string
  laterExpanded: boolean
  selectedId: string | null
  setShowAllInProgress: Dispatch<SetStateAction<boolean>>
  setShowAllWaiting: Dispatch<SetStateAction<boolean>>
  workTypeNavLabels: Readonly<Record<string, string>>
  view: SessionHistoryState['view']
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
  elapsedStartedAtForSession,
  nowMs,
  inboxFilterQuery,
  laterExpanded,
  selectedId,
  setShowAllInProgress,
  setShowAllWaiting,
  workTypeNavLabels,
  view,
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
  const navigationAnchorRows = useMemo(
    () => [
      ...filteredOrderedSessions
        .filter((session) => session.category !== 'later')
        .map((session) => ({ session, groupId: null })),
      ...laterSessionRowsForDisplay(
        filteredOrderedSessions.filter(
          (session) => session.category === 'later',
        ),
      ),
    ],
    [filteredOrderedSessions],
  )
  const navigableRows = useMemo(
    () =>
      navigationAnchorRows.filter(
        ({ session, groupId }) =>
          session.category !== 'later' ||
          (laterExpanded &&
            (groupId === null || !collapsedLaterGroupIds.has(groupId))),
      ),
    [collapsedLaterGroupIds, laterExpanded, navigationAnchorRows],
  )
  const normalizedInboxFilterQuery = formatInboxFilterQuery(inboxFilters)
  const savedViews = useSavedInboxViews(
    inboxSessions,
    normalizedInboxFilterQuery,
    view === 'inbox',
    setError,
  )
  const navigableSessions = useMemo(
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
  const projects = useMemo(
    () => buildBoardProjects(inboxSessions),
    [inboxSessions],
  )
  const workTypeNavGroups = useMemo(
    () =>
      buildWorkTypeNavGroups(
        inboxSessions,
        workTypeNavLabels,
        elapsedStartedAtForSession,
      ),
    [elapsedStartedAtForSession, inboxSessions, workTypeNavLabels],
  )
  const needsActionCount = filteredOrderedSessions.filter(
    (session) => session.category === 'needs_action',
  ).length
  const inboxSort = useInboxSort({
    orderedSessions,
    navigationSessions: filteredOrderedSessions,
    navigableSessions,
    navigableRows,
    selectedId,
    setShowAllInProgress,
    setShowAllWaiting,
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
    workTypeNavGroups,
    needsActionCount,
  }
}
