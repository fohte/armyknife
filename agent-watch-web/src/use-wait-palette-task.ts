import { useCallback, useEffect, useState } from 'react'

import type { WaitPaletteTaskSetup } from '#components/wait-palette-types'
import { getOpenTqTasks, type OpenTqTask } from '#session-task-api'
import type { SessionTaskSetups } from '#use-session-task-setup'
import { rankLinkableTasks, serverQuery } from '#wait-palette-search'

type TaskListResult =
  | { status: 'loading' }
  | { status: 'failed' }
  | { status: 'ready'; tasks: readonly OpenTqTask[] }

type UseWaitPaletteTaskOptions = {
  sessionId: string | null
  sessionTitle: string
  repo: string
  taskSetups: SessionTaskSetups | undefined
}

export function useWaitPaletteTask({
  sessionId,
  sessionTitle,
  repo,
  taskSetups,
}: UseWaitPaletteTaskOptions): WaitPaletteTaskSetup {
  const [listOpen, setListOpen] = useState(false)
  const [query, setQuery] = useState('')
  const [result, setResult] = useState<TaskListResult>({ status: 'loading' })
  const [attempt, setAttempt] = useState(0)

  const closeList = useCallback(() => {
    setListOpen(false)
    setQuery('')
    setResult({ status: 'loading' })
  }, [])

  useEffect(closeList, [closeList, sessionId])

  useEffect(() => {
    if (!listOpen) return
    let isLatest = true
    const timeout = window.setTimeout(
      () => {
        void getOpenTqTasks(serverQuery(query)).match(
          (tasks) => {
            if (isLatest) setResult({ status: 'ready', tasks })
          },
          () => {
            if (isLatest) setResult({ status: 'failed' })
          },
        )
      },
      query.trim() === '' ? 0 : 180,
    )
    return () => {
      isLatest = false
      window.clearTimeout(timeout)
    }
  }, [attempt, listOpen, query])

  const setup =
    sessionId === null ? undefined : taskSetups?.setups.get(sessionId)
  const pending = setup?.pending ?? null

  return {
    repo,
    pending:
      pending === null
        ? null
        : pending.type === 'create'
          ? { type: 'create' }
          : { type: 'link', taskNumber: pending.task.number },
    failure: setup?.failure ?? null,
    unlinkedTaskNumber: setup?.unlinked?.number ?? null,
    taskList: !listOpen
      ? null
      : result.status === 'ready'
        ? {
            query,
            status: result.status,
            tasks: rankLinkableTasks(result.tasks, query),
          }
        : { query, ...result },
    onCreate: () => {
      if (sessionId === null) return
      closeList()
      taskSetups?.start(sessionId, sessionTitle, { type: 'create' })
    },
    onOpenList: () => {
      setListOpen(true)
    },
    onCloseList: closeList,
    onListQueryChange: (nextQuery) => {
      if (nextQuery === query) return
      setQuery(nextQuery)
      // Rows of the previous search must not stay, as Enter links one at once.
      setResult({ status: 'loading' })
    },
    onRetryList: () => {
      setResult({ status: 'loading' })
      setAttempt((current) => current + 1)
    },
    onLink: ({ id, number, title }) => {
      if (sessionId === null) return
      closeList()
      taskSetups?.start(sessionId, sessionTitle, {
        type: 'link',
        task: { id, number, title },
      })
    },
  }
}
