import { useEffect, useRef, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import { codeBlockCommands } from '#components/code-block-commands'
import type { CodeBlockRunState } from '#components/code-block-toolbar'
import type { MarkdownComponentContextValue } from '#components/markdown-component-context'
import { useShellCommands } from '#components/shell-commands'
import {
  SyntaxCodeBlock,
  type SyntaxCodeBlockLink,
} from '#components/syntax-code-block'
import { useCommandActions } from '#components/use-command-actions'

const COUNT_SECONDS = 3

type RunnableCodeBlockProps = {
  code: string
  language: string | undefined
  links?: SyntaxCodeBlockLink[]
  context: NonNullable<MarkdownComponentContextValue['commandContext']>
}

export function RunnableCodeBlock({
  code,
  language,
  links,
  context,
}: RunnableCodeBlockProps) {
  const shellCommands = useShellCommands(language === undefined)
  const commands = codeBlockCommands(code, language, shellCommands)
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
    const request = {
      sessionId: context.sessionId,
      sessionTitle: context.sessionTitle,
      messageText: context.messageText,
      commands,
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
        if (event.key !== 'Escape' || event.isComposing) return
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
    return undefined
  }, [isCounting])

  const command = commands.join('\n')
  // The newest record of this command of this message.
  const action = feedback?.actions.find(
    (candidate) =>
      candidate.kind === 'command' &&
      candidate.sessionId === context.sessionId &&
      candidate.commandMessageText === context.messageText &&
      candidate.command === command,
  )
  const runningSince =
    action?.status === 'runningCommand'
      ? (action.restartedAt ?? action.createdAt)
      : null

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
      }
    }
    if (feedback === null || action === undefined) return { status: 'idle' }
    const output =
      action.commandOutputIndex === undefined
        ? {}
        : {
            onShowOutput: () => {
              feedback.requestCommandOutput(action.id)
            },
          }
    if (action.status === 'ranCommand') {
      return { status: 'succeeded', ...output }
    }
    if (action.status === 'commandTimedOut') {
      return { status: 'timedOut', ...output }
    }
    // A failure without an exit code is left to the toast.
    return action.status === 'commandFailed' && action.exitCode !== undefined
      ? { status: 'failed', exitCode: action.exitCode, ...output }
      : { status: 'idle' }
  }

  return (
    <SyntaxCodeBlock
      code={code}
      language={language ?? 'text'}
      {...(links === undefined ? {} : { links })}
      copyable
      {...(commands.length === 0
        ? {}
        : {
            run: {
              state: runState(),
              onRun: start,
              onCancel: cancel,
              runButtonRef,
              cancelButtonRef,
            },
          })}
    />
  )
}
