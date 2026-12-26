import type { KeyboardEvent } from 'react'

import { isImeKey } from '#components/compose-keys'
import {
  WAIT_PALETTE_SCOPES,
  type WaitPaletteScope,
} from '#components/wait-palette-groups'
import type { WaitCandidate } from '#components/wait-palette-types'

export function handleWaitPaletteKeyDown(
  event: KeyboardEvent<HTMLElement>,
  {
    dialog,
    search,
    isMobile,
    isSubmitting,
    noTask,
    query,
    activeScope,
    activeCandidateId,
    activeCandidateWasNavigated,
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
    noTask: boolean
    query: string
    activeScope: WaitPaletteScope
    activeCandidateId: string | null
    activeCandidateWasNavigated: boolean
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
    !isMobile &&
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
    !noTask &&
    !isSubmitting &&
    activeCandidateId !== null &&
    (query.trim().length === 0 || activeCandidateWasNavigated)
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
    !noTask &&
    !isSubmitting &&
    selectedCandidates.length > 0
  ) {
    event.preventDefault()
    onWait?.()
  }
}
