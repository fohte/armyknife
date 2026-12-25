import { useState } from 'react'

import type { PaletteItem } from '#command-palette-model'
import {
  getCommandPaletteActions,
  type PaletteAction,
} from '#components/command-palette-actions'
import { useCopySessionId } from '#components/use-copy-session-id'
import { useRestartCapability } from '#components/use-restart-capability'
import type { SessionOperation } from '#session-operation-types'
import { tqTaskHref } from '#tq-task-href'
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
  initialSheet,
  onShowSessions,
  onConfirmRestart,
  handlers,
}: {
  initialItem: PaletteItem | null
  initialSheet: boolean
  onShowSessions: (item: PaletteItem) => void
  onConfirmRestart: (session: Session) => void
  handlers: CommandPaletteActionHandlers
}) {
  const [item, setItem] = useState(initialItem)
  // Whether the actions are in the phone's bottom sheet instead of the menu.
  const [sheet, setSheet] = useState(initialSheet)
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

  function open(next: PaletteItem, asSheet = false) {
    setItem(next)
    setSheet(asSheet)
    setActiveIndex(0)
  }

  function run(action: PaletteAction | undefined, target = item) {
    if (action === undefined || target === null) return
    switch (action.id) {
      case 'open':
        if (target.type === 'session') handlers.onOpenSession(target.session.id)
        close()
        return
      case 'open-beside':
        if (target.type === 'session') {
          handlers.onOpenSessionBeside(target.session.id)
        }
        close()
        return
      case 'later':
        if (target.type === 'session') handlers.onLater(target.session.id)
        close()
        return
      case 'copy':
        copySessionId()
        return
      case 'terminal':
        if (target.type === 'session') {
          handlers.onOpenInTerminal(target.session.id)
        }
        return
      case 'close':
        if (target.type === 'session')
          handlers.onCloseSession(target.session.id)
        close()
        return
      case 'restart':
        if (target.type === 'session') onConfirmRestart(target.session)
        close()
        return
      case 'restart-when-idle':
        if (target.type === 'session') {
          handlers.onRestartSession({
            type: 'restart',
            sessionId: target.session.id,
            mode: 'whenIdle',
          })
        }
        close()
        handlers.onClose()
        return
      case 'destination':
        onShowSessions(target)
        close()
        return
      case 'open-tq':
        if (target.type === 'task') {
          window.open(
            tqTaskHref(target.task.id),
            '_blank',
            'noopener,noreferrer',
          )
        }
        close()
        handlers.onClose()
        return
      case 'command':
        if (target.type === 'command') handlers.onRunCommand(target)
        close()
    }
  }

  // ⌘↵ (Ctrl+↵), on the menu's row or on a row of the list.
  function runModEnter(target: PaletteItem | null) {
    const action = getCommandPaletteActions(target).find(
      (action) => action.modEnter === true,
    )
    if (action === undefined) return false
    run(action, target)
    return true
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
      if (!(modKey && runModEnter(item))) run(actions[activeIndex])
    } else if (key !== 'ArrowRight') {
      return false
    }
    return true
  }

  return {
    item,
    sheet: item !== null && sheet,
    actions,
    activeIndex,
    copyStatus,
    open,
    close,
    hover: setActiveIndex,
    run,
    runModEnter,
    handleKey,
  }
}
