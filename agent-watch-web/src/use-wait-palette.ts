import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import type { WaitCandidate } from '#components/wait-palette-types'
import { searchableTaskNumber } from '#task-reference'
import type { PullRequestCondition, Session } from '#types'
import {
  getWaitCandidates,
  type WaitCandidateRecord,
} from '#wait-candidates-api'

type UseWaitPaletteOptions = {
  sessionId: string | null
  sessions: readonly Session[]
  recentSessionIds: readonly string[]
}

export type WaitPaletteState = {
  sessionTitle: string
  sessionCategory: string
  sessionTask: WaitCandidate | null
  linkedSessionCount: number
  relatedCandidates: readonly WaitCandidate[]
  candidates: readonly WaitCandidate[]
  recentCandidates: readonly WaitCandidate[]
  selectedCandidates: readonly WaitCandidate[]
  query: string
  isLoading: boolean
  error: string | null
  setQuery: (query: string) => void
  toggleCandidate: (candidate: WaitCandidate) => void
  removeCandidate: (candidate: WaitCandidate) => void
  setCandidateCondition: (
    candidate: WaitCandidate,
    condition: PullRequestCondition,
  ) => void
}

type WaitCandidateRecordView = WaitCandidate & { reference: string }

function waitCandidateFromRecord(
  candidate: WaitCandidateRecord,
): WaitCandidateRecordView {
  const githubNumber = /\/(?:issues|pull)\/(\d+)(?:\/|$)/.exec(
    candidate.reference,
  )?.[1]
  const number =
    candidate.number ??
    (githubNumber === undefined ? undefined : Number(githubNumber))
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
    ...(number === undefined ? {} : { number }),
    ...(candidate.priority === undefined
      ? {}
      : { priority: candidate.priority }),
    ...(candidate.parentTaskNumber === undefined
      ? {}
      : { parentTaskNumber: candidate.parentTaskNumber }),
    ...(candidate.repository === undefined
      ? {}
      : { repository: candidate.repository }),
    ...(candidate.ciState === undefined ? {} : { ciState: candidate.ciState }),
  }
}

function isWaitableSession(session: Session) {
  return session.category !== 'done' && session.task?.isClosed !== true
}

function isLaterEligibleSession(session: Session) {
  return (
    session.isEnded !== true &&
    session.isArchived !== true &&
    session.isClosed !== true &&
    session.isSweepSignaled !== true
  )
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
    ...(task === null
      ? {}
      : { waitsForTask: `waits for tq-${String(task.number)}` }),
    sessionDetails: { ...session, preview: null },
  }
}

function normalizedQuery(query: string) {
  const trimmed = query.trim()
  const taskOnly = trimmed.startsWith('#')
  return {
    taskOnly,
    text: taskOnly ? trimmed.slice(1).trim() : trimmed,
  }
}

function matchesQuery(candidate: WaitCandidate, query: string) {
  if (query === '') return true
  const session = candidate.sessionDetails
  const searchableValues = [
    candidate.title,
    candidate.detail ?? '',
    candidate.repository ?? '',
    candidate.status ?? '',
    candidate.number === undefined
      ? ''
      : candidate.kind === 'task'
        ? searchableTaskNumber(query, candidate.number)
        : String(candidate.number),
    session?.engine ?? '',
    session?.workType ?? '',
    session?.task?.title ?? '',
    session?.repo ?? '',
  ]
  const normalized = query.toLocaleLowerCase()
  return searchableValues.some((value) =>
    value.toLocaleLowerCase().includes(normalized),
  )
}

function uniqueCandidates(candidates: readonly WaitCandidate[]) {
  const seen = new Set<string>()
  return candidates.filter((candidate) => {
    if (seen.has(candidate.id)) return false
    seen.add(candidate.id)
    return true
  })
}

export function useWaitPalette({
  sessionId,
  sessions,
  recentSessionIds,
}: UseWaitPaletteOptions): WaitPaletteState {
  const [query, setQuery] = useState('')
  const [selectedCandidates, setSelectedCandidates] = useState<WaitCandidate[]>(
    [],
  )
  const [relatedRecords, setRelatedRecords] = useState<
    WaitCandidateRecordView[]
  >([])
  const [searchRecords, setSearchRecords] = useState<WaitCandidateRecordView[]>(
    [],
  )
  const [isLoading, setIsLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const requestId = useRef(0)

  const session = sessions.find(({ id }) => id === sessionId)
  const currentTask = session?.task ?? null
  const currentTaskId = currentTask?.id ?? null
  const linkedSessionCount = useMemo(() => {
    if (currentTaskId === null) return 0
    return sessions.filter(
      (candidate) =>
        isLaterEligibleSession(candidate) &&
        candidate.task?.id === currentTaskId,
    ).length
  }, [currentTaskId, sessions])
  const relatedCandidates = useMemo(() => {
    const relatedTaskReferences = new Set(
      relatedRecords
        .filter(({ kind }) => kind === 'task')
        .map(({ reference }) => reference),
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
        (candidate.kind !== 'task' ||
          !relatedSessionTaskReferences.has(candidate.reference)),
    )
    return [...relatedTasks, ...relatedSessions]
  }, [currentTask, relatedRecords, sessionId, sessions])

  const matchingCandidates = useMemo(() => {
    const { taskOnly, text } = normalizedQuery(query)
    if (text === '' && !taskOnly) return []

    const relatedTaskReferences = new Set(
      relatedCandidates
        .filter(({ kind }) => kind === 'task')
        .map(({ reference }) => reference),
    )
    const relatedIds = new Set(relatedCandidates.map(({ id }) => id))
    const matchingSessions = taskOnly
      ? []
      : sessions
          .filter(
            (candidate) =>
              candidate.id !== sessionId && isWaitableSession(candidate),
          )
          .map(sessionWaitCandidate)
          .filter(
            (candidate) =>
              !relatedIds.has(candidate.id) &&
              (currentTask === null ||
                candidate.reference !== currentTask.id) &&
              matchesQuery(candidate, text),
          )
    const matchingSessionTaskReferences = new Set(
      matchingSessions.flatMap((candidate) =>
        candidate.reference === undefined ? [] : [candidate.reference],
      ),
    )
    const matchingRelated = relatedCandidates.filter(
      (candidate) =>
        (candidate.kind === 'task' || !taskOnly) &&
        matchesQuery(candidate, text) &&
        (candidate.kind !== 'task' ||
          candidate.reference === undefined ||
          !matchingSessionTaskReferences.has(candidate.reference)),
    )
    const matchingTasks = taskOnly
      ? [...relatedCandidates, ...searchRecords].filter(
          (candidate) =>
            candidate.kind === 'task' &&
            matchesQuery(candidate, text) &&
            (currentTask === null || candidate.reference !== currentTask.id),
        )
      : searchRecords.filter(
          (candidate) =>
            matchesQuery(candidate, text) &&
            (currentTask === null || candidate.reference !== currentTask.id) &&
            !relatedTaskReferences.has(candidate.reference) &&
            !matchingSessionTaskReferences.has(candidate.reference),
        )
    return uniqueCandidates([
      ...matchingRelated,
      ...matchingTasks,
      ...matchingSessions,
    ])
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
    // tq's search finds a task by its bare number only.
    const { taskOnly, text } = normalizedQuery(query)
    const requestQuery = text.replace(/^tq-(?=\d+$)/i, '')
    const timeout = window.setTimeout(
      () => {
        setIsLoading(true)
        setError(null)
        void getWaitCandidates(sessionId, requestQuery).match(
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
      query.trim() === '' || (taskOnly && text === '') ? 0 : 180,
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

  const setCandidateCondition = useCallback(
    (candidate: WaitCandidate, condition: PullRequestCondition) => {
      setSelectedCandidates((current) =>
        current.map((selected) =>
          selected.id === candidate.id ? { ...selected, condition } : selected,
        ),
      )
    },
    [],
  )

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
    sessionCategory: session?.category ?? 'needs_action',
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
    linkedSessionCount,
    relatedCandidates,
    candidates: matchingCandidates,
    recentCandidates,
    selectedCandidates,
    query,
    isLoading,
    error,
    setQuery: changeQuery,
    toggleCandidate,
    removeCandidate,
    setCandidateCondition,
  }
}
