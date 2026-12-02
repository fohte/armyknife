import type { Dispatch, SetStateAction } from 'react'
import { useMemo, useRef } from 'react'

import { buildBoardProjects, buildWorkTypeNavGroups } from '#board-model'
import {
  filterInboxSessions,
  formatInboxFilterQuery,
  parseInboxFilterQuery,
} from '#inbox-filter'
import type { SessionHistoryState } from '#session-history'
import type { Session } from '#types'
import { useSavedInboxViews } from '#use-saved-inbox-views'

type UseAppSessionProjectionOptions = {
  optimisticSessions: readonly Session[]
  elapsedStartedAtForSession: (sessionId: string) => number | null
  nowMs: number
  inboxFilterQuery: string
  laterExpanded: boolean
  workTypeNavLabels: Readonly<Record<string, string>>
  view: SessionHistoryState['view']
  setError: Dispatch<SetStateAction<string | null>>
}

export function useAppSessionProjection({
  optimisticSessions,
  elapsedStartedAtForSession,
  nowMs,
  inboxFilterQuery,
  laterExpanded,
  workTypeNavLabels,
  view,
  setError,
}: UseAppSessionProjectionOptions) {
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
    () => projectedSessions.filter((session) => session.isToday === true),
    [projectedSessions],
  )
  const orderedSessions = useMemo(
    () => [
      ...projectedSessions.filter(
        (session) => session.category === 'needs_action',
      ),
      ...projectedSessions.filter((session) => session.category === 'later'),
      ...projectedSessions.filter((session) => session.category === 'waiting'),
      ...projectedSessions.filter(
        (session) => session.category === 'in_progress',
      ),
      ...projectedSessions.filter((session) => session.category === 'done'),
    ],
    [projectedSessions],
  )
  const inboxFilters = useMemo(
    () => parseInboxFilterQuery(inboxFilterQuery),
    [inboxFilterQuery],
  )
  const filteredOrderedSessions = useMemo(
    () => filterInboxSessions(orderedSessions, inboxFilters),
    [inboxFilters, orderedSessions],
  )
  const normalizedInboxFilterQuery = formatInboxFilterQuery(inboxFilters)
  const savedViews = useSavedInboxViews(
    projectedSessions,
    normalizedInboxFilterQuery,
    view === 'inbox',
    setError,
  )
  const navigableSessions = useMemo(
    () =>
      filteredOrderedSessions.filter(
        (session) => laterExpanded || session.category !== 'later',
      ),
    [filteredOrderedSessions, laterExpanded],
  )
  const projects = useMemo(
    () => buildBoardProjects(projectedSessions),
    [projectedSessions],
  )
  const workTypeNavGroups = useMemo(
    () =>
      buildWorkTypeNavGroups(
        projectedSessions,
        workTypeNavLabels,
        elapsedStartedAtForSession,
      ),
    [elapsedStartedAtForSession, projectedSessions, workTypeNavLabels],
  )
  const needsActionCount = filteredOrderedSessions.filter(
    (session) => session.category === 'needs_action',
  ).length

  return {
    sessionsWithElapsedTime: projectedSessions,
    todaySessions,
    orderedSessions,
    navigableSessions,
    savedViews,
    projects,
    workTypeNavGroups,
    needsActionCount,
  }
}
