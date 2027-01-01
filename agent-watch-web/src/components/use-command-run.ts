import { useEffect, useRef, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import type { CodeBlockRunState } from '#components/code-block-toolbar'
import { isImeKey } from '#components/compose-keys'
import type { MarkdownComponentContextValue } from '#components/markdown-component-context'
import {
  findCommandAction,
  useCommandActions,
} from '#components/use-command-actions'
import { useCommandOutput } from '#components/use-command-output'

const COUNT_SECONDS = 3

type UseCommandRunOptions = {
  commands: readonly string[]
  context: NonNullable<MarkdownComponentContextValue['commandContext']>
  // Called when the count ends by itself, while Cancel is still on the page.
  onCountEnd?: (cancelHadFocus: boolean) => void
  // Called before going to the message of the result.
  onShowOutput?: () => void
  // False while there is no place to show the output of the running command.
  showsOutput?: boolean
}

/** Counts down after Run, runs, and follows the record of the run. */
export function useCommandRun({
  commands,
  context,
  onCountEnd,
  onShowOutput,
  showsOutput = true,
}: UseCommandRunOptions) {
  const feedback = useOptionalAsyncActionFeedback()
  const { preview, execute, reportFailure } = useCommandActions()

  const [counting, setCounting] = useState<{
    seconds: number
    cwd: string | null
  } | null>(null)
  const isCounting = counting !== null
  const timer = useRef<number | undefined>(undefined)
  // Tells the answer of a preview whether its countdown is still wanted.
  const countId = useRef(0)
  const runButtonRef = useRef<HTMLButtonElement>(null)
  const cancelButtonRef = useRef<HTMLButtonElement>(null)
  const restoreFocus = useRef(false)
  // The code block toolbar whose Copy takes the focus of a count that ended.
  const endedToolbar = useRef<Element | null>(null)

  const stopCounting = () => {
    window.clearInterval(timer.current)
    setCounting(null)
  }
  const cancel = () => {
    countId.current += 1
    restoreFocus.current = document.activeElement === cancelButtonRef.current
    stopCounting()
  }

  // Runs what was shown when Run was pressed, however the message changes
  // while counting.
  const start = () => {
    const todo = context.todo?.()
    const request = {
      sessionId: context.sessionId,
      sessionTitle: context.sessionTitle,
      messageText: context.messageText,
      commands,
      ...(todo === undefined ? {} : { todo }),
    }
    const id = ++countId.current
    let seconds = COUNT_SECONDS
    setCounting({ seconds, cwd: null })
    window.clearInterval(timer.current)
    timer.current = window.setInterval(() => {
      seconds -= 1
      if (seconds > 0) {
        setCounting((current) => current && { ...current, seconds })
        return
      }
      countId.current += 1
      const cancelHadFocus = document.activeElement === cancelButtonRef.current
      // A key pressed late must not reach the Cancel of the running command.
      if (cancelHadFocus) {
        endedToolbar.current =
          cancelButtonRef.current?.closest('.syntax-code-block-toolbar') ?? null
      }
      onCountEnd?.(cancelHadFocus)
      stopCounting()
      execute(request, context)
    }, 1_000)
    preview(
      request,
      (cwd) => {
        if (countId.current !== id) return
        setCounting((current) => current && { ...current, cwd })
      },
      (error) => {
        if (countId.current !== id) return
        countId.current += 1
        onCountEnd?.(document.activeElement === cancelButtonRef.current)
        stopCounting()
        reportFailure(request, error)
      },
    )
  }

  useEffect(
    () => () => {
      countId.current += 1
      window.clearInterval(timer.current)
    },
    [],
  )

  useEffect(() => {
    if (isCounting) {
      cancelButtonRef.current?.focus()
      // Captured on the window, so that Escape does nothing else while
      // counting, such as interrupting the turn.
      const onKeyDown = (event: KeyboardEvent) => {
        if (event.key !== 'Escape' || isImeKey(event)) return
        event.preventDefault()
        event.stopPropagation()
        cancel()
      }
      window.addEventListener('keydown', onKeyDown, true)
      return () => {
        window.removeEventListener('keydown', onKeyDown, true)
      }
    }
    if (restoreFocus.current) {
      restoreFocus.current = false
      runButtonRef.current?.focus()
    }
    endedToolbar.current
      ?.querySelector<HTMLElement>('.syntax-code-block-copy-button')
      ?.focus({ preventScroll: true })
    endedToolbar.current = null
    return undefined
  }, [isCounting])

  const action = findCommandAction(feedback?.actions ?? [], {
    sessionId: context.sessionId,
    messageText: context.messageText,
    commands,
  })
  const runningSince =
    action?.status === 'runningCommand'
      ? (action.restartedAt ?? action.createdAt)
      : null

  const output = useCommandOutput(
    feedback?.commandRuns,
    {
      sessionId: context.sessionId,
      messageText: context.messageText,
      commands,
    },
    showsOutput &&
      (runningSince !== null || action?.status === 'cancellingCommand'),
  )

  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    if (runningSince === null) return
    setNow(Date.now())
    const interval = window.setInterval(() => {
      setNow(Date.now())
    }, 1_000)
    return () => {
      window.clearInterval(interval)
    }
  }, [runningSince])

  const runState = (): CodeBlockRunState => {
    if (counting !== null) return { status: 'counting', ...counting }
    if (runningSince !== null) {
      return {
        status: 'running',
        elapsedSeconds: Math.max(0, Math.floor((now - runningSince) / 1_000)),
        output,
      }
    }
    if (feedback === null || action === undefined) return { status: 'idle' }
    if (action.status === 'cancellingCommand') {
      return { status: 'cancelling', output }
    }
    const showOutput =
      action.commandOutputIndex === undefined
        ? {}
        : {
            onShowOutput: () => {
              onShowOutput?.()
              feedback.requestCommandOutput(action.id)
            },
          }
    if (action.status === 'ranCommand') {
      return { status: 'succeeded', ...showOutput }
    }
    if (action.status === 'cancelledCommand') {
      return { status: 'cancelled', ...showOutput }
    }
    // A failure without an exit code is left to the toast.
    return action.status === 'commandFailed' && action.exitCode !== undefined
      ? { status: 'failed', exitCode: action.exitCode, ...showOutput }
      : { status: 'idle' }
  }

  return {
    state: runState(),
    start,
    cancel,
    stop: () => {
      if (action !== undefined) feedback?.cancel(action.id)
    },
    runButtonRef,
    cancelButtonRef,
  }
}
