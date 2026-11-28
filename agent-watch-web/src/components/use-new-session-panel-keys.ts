import { type KeyboardEvent as ReactKeyboardEvent } from 'react'

import type { LaunchSessionRequest } from '#new-session-api'
import {
  moveNewSessionRow,
  type NewSessionRow,
  stepOptionValue,
} from '#new-session-rows'
import type { NewSessionState } from '#use-new-session'

type PanelPlace = 'palette' | 'pane'

type UseNewSessionPanelKeysArgs = {
  state: NewSessionState
  place: PanelPlace
  activeRow: NewSessionRow
  setActiveRow: (row: NewSessionRow) => void
  activeDirectoryIndex: number
  setActiveDirectoryIndex: (index: number) => void
  launchPending: boolean
  onOpenForm: () => void
  onStart: (request: LaunchSessionRequest) => void
}

function isImeEnter(event: ReactKeyboardEvent<HTMLTextAreaElement>) {
  if (event.key !== 'Enter') return false
  if (event.nativeEvent.isComposing) return true
  // Some browsers clear isComposing before dispatching the IME confirmation Enter.
  return Reflect.get(event.nativeEvent, 'keyCode') === 229
}

export function useNewSessionPanelKeys({
  state,
  place,
  activeRow,
  setActiveRow,
  activeDirectoryIndex,
  setActiveDirectoryIndex,
  launchPending,
  onOpenForm,
  onStart,
}: UseNewSessionPanelKeysArgs) {
  const choosingDirectory = state.selectedDirectory === null

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (isImeEnter(event)) return
    if (choosingDirectory) {
      if (event.key === 'Enter' && (event.shiftKey || event.altKey)) {
        event.preventDefault()
        return
      }
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault()
        const offset = event.key === 'ArrowDown' ? 1 : -1
        setActiveDirectoryIndex(
          Math.max(
            0,
            Math.min(
              state.directories.length - 1,
              activeDirectoryIndex + offset,
            ),
          ),
        )
        return
      }
      if (
        event.key === 'Enter' ||
        (event.key === 'Tab' && place === 'palette')
      ) {
        event.preventDefault()
        const directory = state.directories[activeDirectoryIndex]
        if (directory === undefined) return
        state.chooseDirectory(directory)
        if (event.key === 'Enter' && place === 'palette') onOpenForm()
        setActiveRow('engine')
      }
      return
    }

    if (event.key === 'Enter' && (event.shiftKey || event.altKey)) {
      event.preventDefault()
      const textarea = event.currentTarget
      textarea.setRangeText(
        '\n',
        textarea.selectionStart,
        textarea.selectionEnd,
        'end',
      )
      state.setInitialMessage(textarea.value)
      return
    }

    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      const next = moveNewSessionRow(
        { engine: state.engine, row: activeRow },
        event.key === 'ArrowDown' ? 'down' : 'up',
      )
      if (next.engine !== state.engine) state.setEngine(next.engine)
      setActiveRow(next.row)
      return
    }

    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      if (activeRow === 'engine') return
      event.preventDefault()
      const direction = event.key === 'ArrowRight' ? 'right' : 'left'
      if (activeRow === 'worktree') {
        const values = [false, true] as const
        const index = values.indexOf(state.worktree)
        const next = Math.max(
          0,
          Math.min(values.length - 1, index + (direction === 'right' ? 1 : -1)),
        )
        state.setWorktree(values[next] ?? false)
      } else if (activeRow === 'model') {
        const options = state.engineOptions[state.engine]
        const models = options.modelOptions?.models ?? []
        const defaultModel = options.modelOptions?.defaultModel ?? null
        const defaultIsListed = models.some(({ id }) => id === defaultModel)
        const current = defaultIsListed
          ? (options.selectedModel ?? defaultModel)
          : options.selectedModel
        const next = stepOptionValue(
          models.map(({ id }) => id),
          current,
          direction,
          defaultModel,
        )
        state.chooseModelFor(state.engine, next === defaultModel ? null : next)
      } else {
        const options = state.engineOptions[state.engine]
        const efforts = options.activeModelOption?.efforts ?? []
        const defaultEffort = options.activeModelOption?.defaultEffort ?? null
        const defaultIsListed =
          defaultEffort !== null && efforts.includes(defaultEffort)
        const current = defaultIsListed
          ? (options.selectedEffort ?? defaultEffort)
          : options.selectedEffort
        const next = stepOptionValue(efforts, current, direction, defaultEffort)
        state.chooseEffortFor(
          state.engine,
          next === defaultEffort ? null : next,
        )
      }
      return
    }

    if (event.key === 'Backspace' && event.currentTarget.value === '') {
      event.preventDefault()
      state.chooseDirectory(null)
      setActiveRow('engine')
      return
    }

    if (event.key === 'Enter') {
      event.preventDefault()
      if (!launchPending) state.start(onStart, state.engine)
    }
  }

  return handleKeyDown
}
