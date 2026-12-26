import { useCallback, useEffect, useRef, useState } from 'react'

import {
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import {
  createSessionTask,
  type LinkableTask,
  linkSessionTask,
} from '#session-task-api'

type SessionTaskRequest =
  { type: 'create' } | { type: 'link'; task: LinkableTask }

type SessionTaskSetup = {
  pending: SessionTaskRequest | null
  failure: {
    // Which of the two buttons the failed request came from.
    from: SessionTaskRequest['type']
    title: string
    reason: string
  } | null
  // A task that was created but could not be linked to the session yet.
  unlinked: LinkableTask | null
  linked: LinkableTask | null
}

export type SessionTaskSetups = {
  setups: ReadonlyMap<string, SessionTaskSetup>
  start: (
    sessionId: string,
    sessionTitle: string,
    request: SessionTaskRequest,
  ) => void
}

const IDLE: SessionTaskSetup = {
  pending: null,
  failure: null,
  unlinked: null,
  linked: null,
}

type UseSessionTaskSetupOptions = {
  // The session whose wait palette is open. Its action has no toast.
  openSessionId: string | null
  onChooseWait: (sessionId: string) => void
}

export function useSessionTaskSetup({
  openSessionId,
  onChooseWait,
}: UseSessionTaskSetupOptions): SessionTaskSetups {
  const startAsyncAction = useAsyncActionStarter(() => undefined)
  const feedback = useOptionalAsyncActionFeedback()
  const presentToast = feedback?.presentToast
  const dismissToast = feedback?.dismissToast
  const [setups, setSetups] = useState<ReadonlyMap<string, SessionTaskSetup>>(
    new Map(),
  )
  // Read through refs, as Retry runs long after the render that started it.
  const setupsRef = useRef(setups)
  const actionIds = useRef(new Map<string, number>())
  const openSessionIdRef = useRef(openSessionId)
  openSessionIdRef.current = openSessionId
  const onChooseWaitRef = useRef(onChooseWait)
  onChooseWaitRef.current = onChooseWait

  const update = useCallback((sessionId: string, setup: SessionTaskSetup) => {
    setupsRef.current = new Map(setupsRef.current).set(sessionId, setup)
    setSetups(setupsRef.current)
  }, [])

  const start = useCallback(
    function start(
      sessionId: string,
      sessionTitle: string,
      request: SessionTaskRequest,
    ) {
      const current = setupsRef.current.get(sessionId) ?? IDLE
      if (current.pending !== null) return
      // Creating again would make a second task, so the first one is linked.
      const sent: SessionTaskRequest =
        request.type === 'create' && current.unlinked !== null
          ? { type: 'link', task: current.unlinked }
          : request
      update(sessionId, { ...current, pending: sent, failure: null })

      const succeed = (task: LinkableTask, title: string) => {
        update(sessionId, { ...IDLE, linked: task })
        return { status: 'sessionTaskSet' as const, title, notes: [] }
      }
      const fail = (
        title: string,
        reason: string,
        unlinked: LinkableTask | null,
      ) => {
        update(sessionId, {
          ...current,
          failure: { from: request.type, title, reason },
          unlinked,
        })
        return {
          status: 'sessionTaskFailed' as const,
          title,
          notes: [{ tone: 'body' as const, text: reason }],
        }
      }
      const run = async () => {
        if (sent.type === 'link') {
          const { task } = sent
          return linkSessionTask(sessionId, task.id).match(
            () => succeed(task, `Linked tq-${String(task.number)}`),
            (error) =>
              fail(
                `Could not link tq-${String(task.number)}`,
                error.message,
                current.unlinked,
              ),
          )
        }
        return createSessionTask(sessionId, sessionTitle).match(
          (created) =>
            succeed(
              { ...created, title: sessionTitle },
              `Created tq-${String(created.number)}`,
            ),
          (error) =>
            error.createdTask === undefined
              ? fail('Could not create the tq task', error.message, null)
              : fail(
                  `Created tq-${String(error.createdTask.number)}, but could not link it to this session`,
                  error.message,
                  { ...error.createdTask, title: sessionTitle },
                ),
        )
      }

      const replacesActionId = actionIds.current.get(sessionId)
      actionIds.current.set(
        sessionId,
        startAsyncAction({
          kind: 'session_task',
          sessionId,
          sessionTitle,
          runningTitle:
            sent.type === 'create'
              ? 'Creating the tq task'
              : `Linking tq-${String(sent.task.number)}`,
          showToast: openSessionIdRef.current !== sessionId,
          ...(replacesActionId === undefined ? {} : { replacesActionId }),
          run,
          onRetry: () => {
            start(sessionId, sessionTitle, request)
          },
          onOpenSession: () => {
            onChooseWaitRef.current(sessionId)
          },
        }),
      )
    },
    [startAsyncAction, update],
  )

  const previousOpenSessionId = useRef(openSessionId)
  useEffect(() => {
    const closed = previousOpenSessionId.current
    previousOpenSessionId.current = openSessionId
    if (closed !== null && closed !== openSessionId) {
      const actionId = actionIds.current.get(closed)
      if (
        actionId !== undefined &&
        setupsRef.current.get(closed)?.pending != null
      ) {
        presentToast?.(actionId)
      }
    }
    if (openSessionId !== null) {
      const actionId = actionIds.current.get(openSessionId)
      if (actionId !== undefined) dismissToast?.(actionId)
    }
  }, [dismissToast, openSessionId, presentToast])

  return { setups, start }
}
