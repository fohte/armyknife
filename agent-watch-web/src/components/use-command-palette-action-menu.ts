import { useState } from 'react'

import type { PaletteItem } from '#command-palette-model'
import {
  getCommandPaletteActions,
  openTqTask,
  type PaletteAction,
} from '#components/command-palette-actions'
import { useCopySessionId } from '#components/use-copy-session-id'
import { useRestartCapability } from '#components/use-restart-capability'
import type { SessionOperation } from '#session-operation-types'
import type { Session } from '#types'

export type CommandPaletteActionHandlers = {
  onClose: () => void
  onCloseSession: (id: string) => void
  onRestartSession: (
    operation: Extract<SessionOperation, { type: 'restart' }>,
  ) => void
  onOpenSession: (id: string) => void
  onOpenSessionBeside: (id: string) => void
  onLater: (id: string) => void
  onOpenInTerminal: (id: string) => void
  onRunCommand: (command: Extract<PaletteItem, { type: 'command' }>) => void
}

export function useCommandPaletteActionMenu({
  initialItem,
  onShowSessions,
  onConfirmRestart,
  handlers,
}: {
  initialItem: PaletteItem | null
  onShowSessions: (item: PaletteItem) => void
  onConfirmRestart: (session: Session) => void
  handlers: CommandPaletteActionHandlers
}) {
  const [item, setItem] = useState(initialItem)
  const [activeIndex, setActiveIndex] = useState(0)
  const canRestart = useRestartCapability(
    item?.type === 'session' ? item.session.id : null,
  )
  const actions = getCommandPaletteActions(item, canRestart)
  const { status: copyStatus, copySessionId } = useCopySessionId(
    item?.type === 'session' ? item.session.id : '',
  )

  function close() {
    setItem(null)
  }

  function open(next: PaletteItem) {
    setItem(next)
    setActiveIndex(0)
  }

  function run(action: PaletteAction | undefined) {
    if (action === undefined || item === null) return
    switch (action.id) {
      case 'open':
        if (item.type === 'session') handlers.onOpenSession(item.session.id)
        close()
        return
      case 'open-beside':
        if (item.type === 'session') {
          handlers.onOpenSessionBeside(item.session.id)
        }
        close()
        return
      case 'later':
        if (item.type === 'session') handlers.onLater(item.session.id)
        close()
        return
      case 'copy':
        copySessionId()
        return
      case 'terminal':
        if (item.type === 'session') {
          handlers.onOpenInTerminal(item.session.id)
        }
        return
      case 'close':
        if (item.type === 'session') handlers.onCloseSession(item.session.id)
        close()
        return
      case 'restart':
        if (item.type === 'session') onConfirmRestart(item.session)
        close()
        return
      case 'restart-when-idle':
        if (item.type === 'session') {
          handlers.onRestartSession({
            type: 'restart',
            sessionId: item.session.id,
            mode: 'whenIdle',
          })
        }
        close()
        handlers.onClose()
        return
      case 'destination':
        onShowSessions(item)
        close()
        return
      case 'open-tq':
        if (item.type === 'task') openTqTask(item.task.id)
        close()
        handlers.onClose()
        return
      case 'command':
        if (item.type === 'command') handlers.onRunCommand(item)
        close()
    }
  }

  // Keys the menu does not take, such as Tab, stay with the palette.
  function handleKey(key: string, ctrlKey: boolean, modKey: boolean) {
    if (item === null) return false
    if (key === 'Escape' || key === 'ArrowLeft') {
      close()
    } else if (key === 'ArrowDown' || (ctrlKey && key === 'n')) {
      setActiveIndex((index) => Math.min(actions.length - 1, index + 1))
    } else if (key === 'ArrowUp' || (ctrlKey && key === 'p')) {
      setActiveIndex((index) => Math.max(0, index - 1))
    } else if (key === 'Enter') {
      const modAction = modKey
        ? actions.find((action) => action.modEnter === true)
        : undefined
      run(modAction ?? actions[activeIndex])
    } else if (key !== 'ArrowRight') {
      return false
    }
    return true
  }

  return {
    item,
    actions,
    activeIndex,
    copyStatus,
    open,
    close,
    hover: setActiveIndex,
    run,
    handleKey,
  }
}
