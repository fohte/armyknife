import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { splitScopePrefix } from '#command-palette-model'
import type {
  WaitCandidate,
  WaitPaletteTaskSetup,
} from '#components/wait-palette-types'
import type { PullRequestCondition, Session } from '#types'
import type { SessionTaskSetups } from '#use-session-task-setup'
import { useWaitPaletteTask } from '#use-wait-palette-task'
import {
  getWaitCandidates,
  type WaitCandidateRecord,
} from '#wait-candidates-api'
import { searchWaitCandidates, toHalfWidth } from '#wait-palette-search'

type UseWaitPaletteOptions = {
  sessionId: string | null
  sessions: readonly Session[]
  recentSessionIds: readonly string[]
  taskSetups?: SessionTaskSetups
}

export type WaitPaletteState = {
  taskSetup: WaitPaletteTaskSetup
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
  const { scope, rest } = splitScopePrefix(query)
  const taskOnly = scope === 'tasks'
  return { taskOnly, text: (taskOnly ? rest : query).trim() }
}

export function useWaitPalette({
  sessionId,
  sessions,
  recentSessionIds,
  taskSetups,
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
  const setup =
    sessionId === null ? undefined : taskSetups?.setups.get(sessionId)
  // A task linked here can be saved on before the session list has it.
  const listedTask = session?.task ?? setup?.linked ?? null
  // The list can also name it before the request has answered.
  const currentTask = setup?.pending ? null : listedTask
  const currentTaskId = currentTask?.id ?? null
  // The session's own task, which it cannot wait for.
  const ownTaskId =
    listedTask?.id ??
    (setup?.pending?.type === 'link' ? setup.pending.task.id : null)
  const taskSetup = useWaitPaletteTask({
    sessionId,
    sessionTitle: session?.title ?? '',
    repo: session?.repo ?? '',
    taskSetups,
  })
  const linkedSessionCount = useMemo(() => {
    if (currentTaskId === null) return 0
    return sessions.filter(
      (candidate) =>
        isLaterEligibleSession(candidate) &&
        (candidate.id === sessionId || candidate.task?.id === currentTaskId),
    ).length
  }, [currentTaskId, sessionId, sessions])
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
      .filter((candidate) => candidate.reference !== ownTaskId)
    const relatedSessionTaskReferences = new Set(
      relatedSessions.flatMap((candidate) =>
        candidate.reference === undefined ? [] : [candidate.reference],
      ),
    )
    const relatedTasks = relatedRecords.filter(
      (candidate) =>
        candidate.reference !== ownTaskId &&
        (candidate.kind !== 'task' ||
          !relatedSessionTaskReferences.has(candidate.reference)),
    )
    return [...relatedTasks, ...relatedSessions]
  }, [ownTaskId, relatedRecords, sessionId, sessions])

  const matchingCandidates = useMemo(() => {
    const { taskOnly, text } = normalizedQuery(query)
    if (text === '' && !taskOnly) return []

    return searchWaitCandidates({
      text,
      taskOnly,
      relatedCandidates,
      searchRecords,
      sessions: sessions
        .filter(
          (candidate) =>
            candidate.id !== sessionId && isWaitableSession(candidate),
        )
        .map((candidate) => ({
          session: candidate,
          candidate: sessionWaitCandidate(candidate),
        })),
      ownTaskId,
      recentSessionIds,
    })
  }, [
    ownTaskId,
    query,
    recentSessionIds,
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
          !relatedIds.has(candidate.id) && candidate.reference !== ownTaskId,
      )
  }, [ownTaskId, recentSessionIds, relatedCandidates, sessionId, sessions])

  const reset = useCallback(() => {
    requestId.current += 1
    setQuery('')
    setSelectedCandidates([])
    setRelatedRecords([])
    setSearchRecords([])
    setIsLoading(false)
    setError(null)
  }, [])

  // Declared before the fetch effect, which must take its request id after this.
  // `sessionId` is a dependency so that nothing carries over between sessions.
  useEffect(reset, [reset, sessionId])

  useEffect(() => {
    if (sessionId === null) return

    const currentRequestId = ++requestId.current
    // tq's search finds a task by its bare number only.
    const { taskOnly, text } = normalizedQuery(query)
    const requestQuery = toHalfWidth(text).replace(/^tq-(?=\d+$)/i, '')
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
    // The related candidates depend on the task of the session.
  }, [currentTaskId, query, sessionId])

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

  return {
    taskSetup,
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
    selectedCandidates: selectedCandidates.filter(
      (candidate) => ownTaskId === null || candidate.reference !== ownTaskId,
    ),
    query,
    isLoading,
    error,
    setQuery: changeQuery,
    toggleCandidate,
    removeCandidate,
    setCandidateCondition,
  }
}
