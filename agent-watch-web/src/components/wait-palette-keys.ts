import type { KeyboardEvent } from 'react'

import { isImeKey } from '#components/compose-keys'
import {
  WAIT_PALETTE_SCOPES,
  type WaitPaletteScope,
} from '#components/wait-palette-groups'
import type { WaitCandidate } from '#components/wait-palette-types'
import type { OpenTqTask } from '#session-task-api'

export function handleTaskListKeyDown(
  event: KeyboardEvent<HTMLElement>,
  {
    search,
    tasks,
    activeIndex,
    onBack,
    onNavigate,
    onLink,
  }: {
    search: HTMLInputElement | null
    tasks: readonly OpenTqTask[]
    // Null where no row is picked for Enter, as on a phone.
    activeIndex: number | null
    onBack: () => void
    onNavigate: (index: number) => void
    onLink: (task: OpenTqTask) => void
  },
) {
  if (event.nativeEvent.isComposing) return
  if (event.key === 'Escape') {
    event.preventDefault()
    onBack()
    return
  }
  if (event.target !== search || activeIndex === null) return
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault()
    if (tasks.length === 0) return
    const step = event.key === 'ArrowDown' ? 1 : -1
    onNavigate((activeIndex + step + tasks.length) % tasks.length)
    return
  }
  // A held Enter that opened the list must not go on to link a task.
  if (event.key === 'Enter' && !event.repeat && !isImeKey(event)) {
    event.preventDefault()
    const task = tasks[activeIndex]
    if (task !== undefined) onLink(task)
  }
}

export function handleWaitPaletteKeyDown(
  event: KeyboardEvent<HTMLElement>,
  {
    dialog,
    search,
    isMobile,
    isSubmitting,
    canSave,
    query,
    activeScope,
    activeCandidateId,
    keyboardCandidates,
    selectedCandidates,
    onCancel,
    onSelectScope,
    onNavigate,
    onToggleCandidate,
    onRemoveCandidate,
    onWait,
  }: {
    dialog: HTMLElement | null
    search: HTMLInputElement | null
    isMobile: boolean
    isSubmitting: boolean
    // Whether there is a tq task to save the picked candidates on.
    canSave: boolean
    query: string
    activeScope: WaitPaletteScope
    activeCandidateId: string | null
    keyboardCandidates: readonly WaitCandidate[]
    selectedCandidates: readonly WaitCandidate[]
    onCancel: (() => void) | undefined
    onSelectScope: (scope: WaitPaletteScope) => void
    onNavigate: (candidateId: string) => void
    onToggleCandidate: ((candidate: WaitCandidate) => void) | undefined
    onRemoveCandidate: ((candidate: WaitCandidate) => void) | undefined
    onWait: (() => void) | undefined
  },
) {
  if (event.nativeEvent.isComposing) return
  if (event.key === 'Escape') {
    event.preventDefault()
    if (!isSubmitting) onCancel?.()
    return
  }
  const inSearch = event.target === search
  if (event.key === 'Tab' && event.shiftKey && inSearch) {
    // Shortcut to the summary: forward Tab does not lead there from here, and
    // Shift+Tab would otherwise go to the chips.
    const condition = dialog?.querySelector<HTMLElement>(
      '.wait-condition-trigger',
    )
    if (condition) {
      event.preventDefault()
      condition.focus()
    }
    return
  }
  if (event.key === 'Tab' && !event.shiftKey && !isMobile && inSearch) {
    event.preventDefault()
    const index = WAIT_PALETTE_SCOPES.findIndex(
      ([value]) => value === activeScope,
    )
    const next = WAIT_PALETTE_SCOPES[(index + 1) % WAIT_PALETTE_SCOPES.length]
    onSelectScope(next?.[0] ?? 'all')
    return
  }
  const lastSelected = selectedCandidates.at(-1)
  if (
    event.key === 'Backspace' &&
    inSearch &&
    query === '' &&
    // A held key that just emptied the search must not go on to the items.
    !event.repeat &&
    !isImeKey(event) &&
    !isSubmitting &&
    lastSelected !== undefined
  ) {
    event.preventDefault()
    onRemoveCandidate?.(lastSelected)
    return
  }
  if (
    inSearch &&
    (event.key === 'ArrowDown' || event.key === 'ArrowUp') &&
    !isSubmitting &&
    keyboardCandidates.length > 0
  ) {
    event.preventDefault()
    const currentIndex = keyboardCandidates.findIndex(
      (candidate) => candidate.id === activeCandidateId,
    )
    const step = event.key === 'ArrowDown' ? 1 : -1
    const nextIndex =
      currentIndex === -1
        ? step === 1
          ? 0
          : keyboardCandidates.length - 1
        : (currentIndex + step + keyboardCandidates.length) %
          keyboardCandidates.length
    const nextCandidate = keyboardCandidates[nextIndex]
    if (nextCandidate !== undefined) onNavigate(nextCandidate.id)
    return
  }
  if (
    event.key === ' ' &&
    inSearch &&
    !isSubmitting &&
    activeCandidateId !== null
  ) {
    const activeCandidate = keyboardCandidates.find(
      (candidate) => candidate.id === activeCandidateId,
    )
    if (activeCandidate !== undefined) {
      event.preventDefault()
      onToggleCandidate?.(activeCandidate)
    }
    return
  }
  if (
    event.key === 'Enter' &&
    (event.metaKey || event.ctrlKey) &&
    canSave &&
    !isSubmitting &&
    selectedCandidates.length > 0
  ) {
    event.preventDefault()
    onWait?.()
  }
}
