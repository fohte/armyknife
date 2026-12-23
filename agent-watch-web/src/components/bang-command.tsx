import { useState } from 'react'

import type { AsyncActionOutcome } from '#async-action-model'
import {
  BangCommandButton,
  type CommandStatus,
} from '#components/bang-command-button'
import { BangCommandDialog } from '#components/bang-command-dialog'
import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { useCommandActions } from '#components/use-command-actions'

type BangCommandActionsProps = {
  command: string
  messageText: string
  sessionTitle: string
  sessionId: string
  mobile?: boolean
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
}

export function BangCommandActions({
  command,
  messageText,
  sessionTitle,
  sessionId,
  mobile = false,
  onCommandExecuted,
  onCommandStarted,
}: BangCommandActionsProps) {
  const { preview, execute } = useCommandActions()
  const [dialogOpen, setDialogOpen] = useState(false)
  const [cwd, setCwd] = useState('')
  const [busy, setBusy] = useState(false)
  const [status, setStatus] = useState<CommandStatus>('idle')
  const [message, setMessage] = useState<string>()
  const request = {
    sessionId,
    sessionTitle,
    messageText,
    commands: [command],
  }

  const openDialog = () => {
    setBusy(true)
    setStatus('running')
    preview(
      request,
      (nextCwd) => {
        setCwd(nextCwd)
        setBusy(false)
        setStatus('idle')
        setDialogOpen(true)
      },
      (error) => {
        setBusy(false)
        setStatus('failed')
        setMessage(error.message)
      },
    )
  }

  const onFinished = (outcome: AsyncActionOutcome) => {
    setBusy(false)
    setStatus(outcome.status === 'ranCommand' ? 'succeeded' : 'failed')
    if (outcome.status === 'ranCommand') setMessage('Completed')
    else if (outcome.status === 'commandTimedOut') setMessage('Timed out')
    else if (outcome.status === 'commandFailed') {
      setMessage(
        outcome.error ?? `Failed (exit code ${String(outcome.exitCode)})`,
      )
    }
  }

  const confirm = () => {
    if (busy) return
    setDialogOpen(false)
    setBusy(true)
    setStatus('running')
    execute(request, { onCommandExecuted, onCommandStarted, onFinished })
  }

  return (
    <span className="bang-command-actions">
      <BangCommandButton
        label={
          status === 'succeeded'
            ? 'Succeeded'
            : status === 'failed'
              ? 'Failed'
              : 'Run command 1'
        }
        busy={busy}
        {...(message === undefined ? {} : { message })}
        onClick={openDialog}
        status={status}
      />
      <BangCommandDialog
        command={command}
        cwd={cwd}
        mobile={mobile}
        onCancel={() => {
          setDialogOpen(false)
        }}
        onConfirm={confirm}
        open={dialogOpen}
      />
    </span>
  )
}
