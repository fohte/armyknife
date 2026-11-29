import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import type { WaitCandidate, WaitPaletteScope } from '#components/wait-palette'
import type { Session } from '#types'
import { getWaitCandidates } from '#wait-candidates-api'

type UseWaitPaletteOptions = {
  sessionId: string | null
  sessions: readonly Session[]
  recentSessionIds: readonly string[]
}

export type WaitPaletteState = {
  sessionTitle: string
  sessionTask: WaitCandidate | null
  relatedCandidates: readonly WaitCandidate[]
  candidates: readonly WaitCandidate[]
  recentCandidates: readonly WaitCandidate[]
  selectedCandidates: readonly WaitCandidate[]
  query: string
  activeScope: WaitPaletteScope
  isLoading: boolean
  error: string | null
  setQuery: (query: string) => void
  setActiveScope: (scope: WaitPaletteScope) => void
  toggleCandidate: (candidate: WaitCandidate) => void
  removeCandidate: (candidate: WaitCandidate) => void
}

type WaitCandidateRecordView = WaitCandidate & { reference: string }

type WaitCandidateRecord = {
  kind: 'task' | 'issue' | 'pull_request'
  reference: string
  title: string
  state: string
  isResolved: boolean
}

function waitCandidateFromRecord(
  candidate: WaitCandidateRecord,
): WaitCandidateRecordView {
  const githubNumber = /\/(?:issues|pull)\/(\d+)(?:\/|$)/.exec(
    candidate.reference,
  )?.[1]
  return {
    id: `${candidate.kind}:${candidate.reference}`,
    reference: candidate.reference,
    kind:
      candidate.kind === 'task'
        ? 'task'
        : candidate.kind === 'issue'
          ? 'issue'
          : 'pull-request',
    title: candidate.title,
    status: candidate.state.replaceAll('_', ' '),
    ...(githubNumber === undefined ? {} : { number: Number(githubNumber) }),
  }
}

function isWaitableSession(session: Session) {
  return session.category !== 'done'
}

function sessionWaitCandidate(session: Session): WaitCandidate {
  const task = session.task
  return {
    id: `session:${session.id}`,
    ...(task === null ? {} : { reference: task.id }),
    kind: 'session',
    title: session.title,
    detail: session.repo,
    status: session.category.replaceAll('_', ' '),
    disabled: task === null,
    ...(task === null ? {} : { waitsForTask: `tq #${String(task.number)}` }),
  }
}

function matchesQuery(candidate: WaitCandidate, query: string) {
  const normalizedQuery = query.trim().toLocaleLowerCase()
  if (normalizedQuery === '') return false
  return [candidate.title, candidate.detail ?? '', candidate.status ?? ''].some(
    (value) => value.toLocaleLowerCase().includes(normalizedQuery),
  )
}

export function useWaitPalette({
  sessionId,
  sessions,
  recentSessionIds,
}: UseWaitPaletteOptions): WaitPaletteState {
  const [query, setQuery] = useState('')
  const [activeScope, setActiveScope] = useState<WaitPaletteScope>('all')
  const [selectedCandidates, setSelectedCandidates] = useState<WaitCandidate[]>(
    [],
  )
  const [relatedRecords, setRelatedRecords] = useState<
    ReturnType<typeof waitCandidateFromRecord>[]
  >([])
  const [searchRecords, setSearchRecords] = useState<
    ReturnType<typeof waitCandidateFromRecord>[]
  >([])
  const [isLoading, setIsLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const requestId = useRef(0)

  const session = sessions.find(({ id }) => id === sessionId)
  const currentTask = session?.task ?? null
  const relatedCandidates = useMemo(() => {
    const relatedTaskReferences = new Set(
      relatedRecords.map(({ reference }) => reference),
    )
    const relatedSessions = sessions
      .filter(
        (candidate) =>
          candidate.id !== sessionId &&
          isWaitableSession(candidate) &&
          (candidate.parent?.id === sessionId ||
            candidate.ancestorSessionIds.includes(sessionId ?? '') ||
            (candidate.task !== null &&
              relatedTaskReferences.has(candidate.task.id))),
      )
      .map(sessionWaitCandidate)
      .filter(
        (candidate) =>
          currentTask === null || candidate.reference !== currentTask.id,
      )
    const relatedSessionTaskReferences = new Set(
      relatedSessions.flatMap((candidate) =>
        candidate.reference === undefined ? [] : [candidate.reference],
      ),
    )
    const relatedTasks = relatedRecords.filter(
      (candidate) =>
        (currentTask === null || candidate.reference !== currentTask.id) &&
        !relatedSessionTaskReferences.has(candidate.reference),
    )
    return [...relatedTasks, ...relatedSessions]
  }, [currentTask, relatedRecords, sessionId, sessions])
  const matchingCandidates = useMemo(() => {
    const relatedIds = new Set(relatedCandidates.map(({ id }) => id))
    const taskCandidates = searchRecords.filter(
      (candidate) =>
        !relatedIds.has(candidate.id) &&
        (currentTask === null || candidate.reference !== currentTask.id),
    )
    const sessionCandidates = sessions
      .filter(
        (candidate) =>
          candidate.id !== sessionId && isWaitableSession(candidate),
      )
      .map(sessionWaitCandidate)
      .filter(
        (candidate) =>
          !relatedIds.has(candidate.id) &&
          (currentTask === null || candidate.reference !== currentTask.id) &&
          matchesQuery(candidate, query),
      )
    const sessionTaskReferences = new Set(
      sessionCandidates.flatMap((candidate) =>
        candidate.reference === undefined ? [] : [candidate.reference],
      ),
    )
    const uniqueTaskCandidates = taskCandidates.filter(
      (candidate) => !sessionTaskReferences.has(candidate.reference),
    )
    return [...uniqueTaskCandidates, ...sessionCandidates]
  }, [
    currentTask,
    query,
    relatedCandidates,
    searchRecords,
    sessionId,
    sessions,
  ])
  const recentCandidates = useMemo(() => {
    const relatedIds = new Set(relatedCandidates.map(({ id }) => id))
    const recentSessionIdSet = new Set(recentSessionIds)
    return sessions
      .filter(
        (candidate) =>
          candidate.id !== sessionId &&
          recentSessionIdSet.has(candidate.id) &&
          isWaitableSession(candidate),
      )
      .map(sessionWaitCandidate)
      .filter(
        (candidate) =>
          !relatedIds.has(candidate.id) &&
          (currentTask === null || candidate.reference !== currentTask.id),
      )
  }, [currentTask, recentSessionIds, relatedCandidates, sessionId, sessions])

  useEffect(() => {
    if (sessionId === null) return

    const currentRequestId = ++requestId.current
    const timeout = window.setTimeout(
      () => {
        setIsLoading(true)
        setError(null)
        void getWaitCandidates(sessionId, query).match(
          (response) => {
            if (currentRequestId !== requestId.current) return
            setRelatedRecords(
              response.related
                .filter(
                  (candidate: WaitCandidateRecord) => !candidate.isResolved,
                )
                .map(waitCandidateFromRecord),
            )
            setSearchRecords(
              response.search
                .filter(
                  (candidate: WaitCandidateRecord) => !candidate.isResolved,
                )
                .map(waitCandidateFromRecord),
            )
            setIsLoading(false)
          },
          () => {
            if (currentRequestId !== requestId.current) return
            setError('Could not load wait candidates.')
            setIsLoading(false)
          },
        )
      },
      query.trim() === '' ? 0 : 180,
    )

    return () => {
      window.clearTimeout(timeout)
      requestId.current += 1
    }
  }, [query, sessionId])

  const toggleCandidate = useCallback((candidate: WaitCandidate) => {
    if (candidate.disabled === true || candidate.reference === undefined) return
    setSelectedCandidates((current) =>
      current.some(({ id }) => id === candidate.id)
        ? current.filter(({ id }) => id !== candidate.id)
        : [...current, candidate],
    )
  }, [])

  const removeCandidate = useCallback((candidate: WaitCandidate) => {
    setSelectedCandidates((current) =>
      current.filter(({ id }) => id !== candidate.id),
    )
  }, [])

  const changeQuery = useCallback(
    (nextQuery: string) => {
      if (nextQuery === query) return
      setQuery(nextQuery)
      setSearchRecords([])
      setIsLoading(true)
      setError(null)
    },
    [query],
  )

  const reset = useCallback(() => {
    requestId.current += 1
    setQuery('')
    setActiveScope('all')
    setSelectedCandidates([])
    setRelatedRecords([])
    setSearchRecords([])
    setIsLoading(false)
    setError(null)
  }, [])

  useEffect(() => {
    if (sessionId === null) reset()
  }, [reset, sessionId])

  return {
    sessionTitle: session?.title ?? '',
    sessionTask:
      currentTask === null
        ? null
        : {
            id: `task:${currentTask.id}`,
            reference: currentTask.id,
            kind: 'task',
            title: currentTask.title,
            number: currentTask.number,
          },
    relatedCandidates,
    candidates: matchingCandidates,
    recentCandidates,
    selectedCandidates,
    query,
    activeScope,
    isLoading,
    error,
    setQuery: changeQuery,
    setActiveScope,
    toggleCandidate,
    removeCandidate,
  }
}
