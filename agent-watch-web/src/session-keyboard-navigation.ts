import { useEffect } from 'react'

import {
  type HistoryMode,
  isInboxListHidden,
  type SessionHistoryState,
} from '#session-history'
import { unpinSessionInfo } from '#session-info-layout'
import {
  getLaterPresetShortcut,
  getSessionShortcutAction,
  type LaterPreset,
  moveSessionNavigationRow,
  type SessionNavigationRow,
} from '#session-navigation'
import type { Session } from '#types'

type SessionKeyboardNavigationOptions = {
  isMobile: boolean
  laterSessionId: string | null
  laterSubmissionInFlight: { current: boolean }
  closeLater: () => void
  closeSession: (sessionId: string) => void
  submitLater: (sessionId: string, preset: LaterPreset) => void
  openWaitPalette: (sessionId: string) => void
  closableSessions: readonly Session[]
  inboxSessions: readonly Session[]
  navigationRows: readonly SessionNavigationRow[]
  navigationAnchorRows: readonly SessionNavigationRow[]
  openLater: (sessionId: string) => void
  selectedId: string | null
  selectedGroupId: string | null
  setSelectedInboxRow: (
    row: {
      sessionId: string
      groupId: string | null
    } | null,
  ) => void
  conversationOpen: boolean
  newSessionMode: SessionHistoryState['newSessionMode']
  navigate: (
    update: (current: SessionHistoryState) => SessionHistoryState,
    mode?: HistoryMode,
  ) => void
  toggleSessionInfo: () => void
  // False where no conversation is beside the list to hold the column.
  sessionInfoAvailable?: boolean
  focusComposer: () => boolean
  openNewSession: () => void
}

export function useSessionKeyboardNavigation({
  isMobile,
  laterSessionId,
  laterSubmissionInFlight,
  closeLater,
  closeSession,
  submitLater,
  openWaitPalette,
  closableSessions,
  inboxSessions,
  navigationRows,
  navigationAnchorRows,
  openLater,
  selectedId,
  selectedGroupId,
  setSelectedInboxRow,
  conversationOpen,
  newSessionMode,
  navigate,
  toggleSessionInfo,
  sessionInfoAvailable = true,
  focusComposer,
  openNewSession,
}: SessionKeyboardNavigationOptions) {
  useEffect(() => {
    // The new session form hides the selected session, so no key may act on it.
    const sessionShown = newSessionMode !== 'form'
    const inboxListShown = !isInboxListHidden({
      conversationOpen,
      newSessionMode,
    })
    const onKeyDown = (event: KeyboardEvent) => {
      const isNewSessionShortcut =
        event.metaKey &&
        !event.ctrlKey &&
        !event.shiftKey &&
        !event.altKey &&
        !event.isComposing &&
        event.key.toLowerCase() === 'n'
      if (
        event.defaultPrevented ||
        document.querySelector('[aria-modal="true"]') !== null ||
        event.altKey ||
        (event.target instanceof HTMLElement &&
          (event.target.isContentEditable ||
            ['INPUT', 'TEXTAREA', 'SELECT'].includes(event.target.tagName)) &&
          !isNewSessionShortcut)
      ) {
        return
      }

      if (
        !isMobile &&
        event.metaKey &&
        event.key === '.' &&
        selectedId !== null &&
        sessionShown &&
        sessionInfoAvailable
      ) {
        event.preventDefault()
        if (!unpinSessionInfo()) toggleSessionInfo()
        return
      }

      if (laterSessionId !== null) {
        if (event.key === 'Escape') {
          event.preventDefault()
          if (!laterSubmissionInFlight.current) {
            closeLater()
          }
          return
        }
        if (laterSubmissionInFlight.current) return
        if (isMobile) {
          return
        }
        if (event.ctrlKey || event.metaKey) return
        if (event.key === '6') {
          event.preventDefault()
          openWaitPalette(laterSessionId)
          return
        }
        const preset = getLaterPresetShortcut(event.key)
        if (preset !== null) {
          event.preventDefault()
          submitLater(laterSessionId, preset)
        }
        return
      }

      if (isMobile) return

      if (isNewSessionShortcut) {
        event.preventDefault()
        openNewSession()
        return
      }

      if (event.ctrlKey || event.metaKey) return

      const action = getSessionShortcutAction(event.key, event.shiftKey)
      if (action?.type === 'move' && inboxListShown) {
        event.preventDefault()
        const selectedRow = moveSessionNavigationRow(
          navigationRows,
          selectedId,
          selectedGroupId,
          action.key,
          navigationAnchorRows,
        )
        // With no listed row, the open conversation has to stay.
        if (selectedRow === null) return
        setSelectedInboxRow({
          sessionId: selectedRow.session.id,
          groupId: selectedRow.groupId,
        })
        navigate(
          (current) => ({ ...current, selectedId: selectedRow.session.id }),
          'replace',
        )
      } else if (action?.type === 'new-session') {
        event.preventDefault()
        openNewSession()
      } else if (action?.type === 'focus-composer' && focusComposer()) {
        event.preventDefault()
      } else if (
        action?.type === 'later' &&
        selectedId !== null &&
        sessionShown
      ) {
        event.preventDefault()
        openLater(selectedId)
      } else if (
        action?.type === 'close' &&
        selectedId !== null &&
        sessionShown &&
        // Without the list, its filter and folded groups hide nothing.
        (inboxListShown ? closableSessions : inboxSessions).some(
          (session) => session.id === selectedId,
        )
      ) {
        event.preventDefault()
        closeSession(selectedId)
      }
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [
    closeLater,
    closeSession,
    isMobile,
    laterSessionId,
    laterSubmissionInFlight,
    navigate,
    navigationRows,
    navigationAnchorRows,
    closableSessions,
    inboxSessions,
    openLater,
    openWaitPalette,
    selectedId,
    selectedGroupId,
    setSelectedInboxRow,
    submitLater,
    toggleSessionInfo,
    sessionInfoAvailable,
    focusComposer,
    openNewSession,
    conversationOpen,
    newSessionMode,
  ])
}
