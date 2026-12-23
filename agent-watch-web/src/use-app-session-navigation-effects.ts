import type { Dispatch, SetStateAction } from 'react'
import { useEffect, useRef } from 'react'

import type { InboxSort } from '#inbox-sort'
import type { SessionHistoryState } from '#session-history'
import { useSessionKeyboardNavigation } from '#session-keyboard-navigation'
import type { LaterPreset, SessionNavigationRow } from '#session-navigation'
import type { Session } from '#types'

type UseAppSessionNavigationEffectsOptions = {
  isMobile: boolean
  navigableSessions: readonly Session[]
  inboxSessions: readonly Session[]
  navigationRows: readonly SessionNavigationRow[]
  navigationAnchorRows: readonly SessionNavigationRow[]
  sort: InboxSort
  inboxFilterQuery: string
  inProgressExpanded: boolean
  conversationOpen: boolean
  selectedId: string | null
  selectedGroupId: string | null
  setSelectedInboxRow: (
    row: {
      sessionId: string
      groupId: string | null
    } | null,
  ) => void
  showAllInProgress: boolean
  showAllWaiting: boolean
  view: SessionHistoryState['view']
  waitingExpanded: boolean
  setWaitingExpanded: Dispatch<SetStateAction<boolean>>
  selectedSession: Session | undefined
  setLaterExpanded: Dispatch<SetStateAction<boolean>>
  laterSessionId: string | null
  laterSubmissionInFlight: { current: boolean }
  closeLater: () => void
  requestCloseSession: (sessionId: string) => void
  submitLater: (sessionId: string, preset: LaterPreset) => void
  openWaitPalette: (sessionId: string) => void
  openLater: (sessionId: string) => void
  navigate: (
    update: (current: SessionHistoryState) => SessionHistoryState,
    mode?: 'push' | 'replace',
  ) => void
  toggleSessionInfo: () => void
  focusComposer: () => boolean
  newSessionMode: SessionHistoryState['newSessionMode']
  openNewSession: (mode: 'form' | 'palette') => void
}

export function useAppSessionNavigationEffects({
  isMobile,
  navigableSessions,
  inboxSessions,
  navigationRows,
  navigationAnchorRows,
  sort,
  inboxFilterQuery,
  inProgressExpanded,
  conversationOpen,
  selectedId,
  selectedGroupId,
  setSelectedInboxRow,
  showAllInProgress,
  showAllWaiting,
  view,
  waitingExpanded,
  setWaitingExpanded,
  selectedSession,
  setLaterExpanded,
  laterSessionId,
  laterSubmissionInFlight,
  closeLater,
  requestCloseSession,
  submitLater,
  openWaitPalette,
  openLater,
  navigate,
  toggleSessionInfo,
  focusComposer,
  newSessionMode,
  openNewSession,
}: UseAppSessionNavigationEffectsOptions) {
  const lastScrollContext = useRef<{
    selectedId: string | null
    selectedGroupId: string | null
    sort: InboxSort
    filterQuery: string
    rowVisible: boolean
  }>({
    selectedId: null,
    selectedGroupId: null,
    sort,
    filterQuery: inboxFilterQuery,
    rowVisible: false,
  })
  const selectedWaitingIndex = navigableSessions
    .filter((session) => session.category === 'waiting')
    .findIndex((session) => session.id === selectedId)

  useEffect(() => {
    if (isMobile && selectedWaitingIndex >= 0) {
      setWaitingExpanded(true)
    }
  }, [isMobile, selectedId, selectedWaitingIndex, setWaitingExpanded])

  useEffect(() => {
    if (view !== 'inbox' || selectedId === null) {
      lastScrollContext.current = {
        selectedId: null,
        selectedGroupId: null,
        sort,
        filterQuery: inboxFilterQuery,
        rowVisible: false,
      }
      return
    }

    const selectedRow = document.querySelector<HTMLButtonElement>(
      '[data-session-row][aria-current="true"]',
    )
    const previousContext = lastScrollContext.current
    const selectionChanged = previousContext.selectedId !== selectedId
    const occurrenceChanged =
      previousContext.selectedGroupId !== selectedGroupId
    const inboxQueryChanged =
      previousContext.sort !== sort ||
      previousContext.filterQuery !== inboxFilterQuery
    const becameVisible = selectedRow !== null && !previousContext.rowVisible

    if (
      selectedRow !== null &&
      (selectionChanged ||
        occurrenceChanged ||
        inboxQueryChanged ||
        becameVisible)
    ) {
      selectedRow.scrollIntoView({ block: 'nearest' })
    }
    lastScrollContext.current = {
      selectedId,
      selectedGroupId,
      sort,
      filterQuery: inboxFilterQuery,
      rowVisible: selectedRow !== null,
    }
  }, [
    navigableSessions,
    navigationRows,
    navigationAnchorRows,
    sort,
    inboxFilterQuery,
    inProgressExpanded,
    conversationOpen,
    selectedId,
    selectedGroupId,
    showAllInProgress,
    showAllWaiting,
    view,
    waitingExpanded,
  ])

  useEffect(() => {
    if (selectedSession?.category === 'later') {
      setLaterExpanded(true)
    }
  }, [selectedSession?.category, setLaterExpanded])

  useSessionKeyboardNavigation({
    isMobile,
    laterSessionId,
    laterSubmissionInFlight,
    closeLater,
    closeSession: requestCloseSession,
    submitLater,
    openWaitPalette,
    navigableSessions,
    inboxSessions,
    navigationRows,
    navigationAnchorRows,
    openLater,
    selectedId,
    selectedGroupId,
    setSelectedInboxRow,
    view,
    conversationOpen,
    newSessionMode,
    navigate,
    toggleSessionInfo,
    focusComposer,
    openNewSession: () => {
      if (newSessionMode === null) openNewSession('form')
    },
  })
}
