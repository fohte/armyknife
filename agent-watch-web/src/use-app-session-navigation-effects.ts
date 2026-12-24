import type { Dispatch, SetStateAction } from 'react'
import { useEffect, useRef } from 'react'

import { listInboxItems } from '#inbox-items'
import type { InboxSort } from '#inbox-sort'
import type { SessionHistoryState } from '#session-history'
import { useSessionKeyboardNavigation } from '#session-keyboard-navigation'
import type { LaterPreset, SessionNavigationRow } from '#session-navigation'
import type { Session } from '#types'

type UseAppSessionNavigationEffectsOptions = {
  isMobile: boolean
  navigableSessions: readonly Session[]
  closableSessions: readonly Session[]
  inboxSessions: readonly Session[]
  navigationRows: readonly SessionNavigationRow[]
  navigationAnchorRows: readonly SessionNavigationRow[]
  sort: InboxSort
  inboxFilterQuery: string
  conversationOpen: boolean
  selectedId: string | null
  selectedGroupId: string | null
  selectedInboxRow: { sessionId: string; groupId: string | null } | null
  setSelectedInboxRow: (
    row: {
      sessionId: string
      groupId: string | null
    } | null,
  ) => void
  view: SessionHistoryState['view']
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
  sessionInfoAvailable: boolean
  focusComposer: () => boolean
  newSessionMode: SessionHistoryState['newSessionMode']
  openNewSession: (mode: 'form' | 'palette') => void
}

export function useAppSessionNavigationEffects({
  isMobile,
  navigableSessions,
  closableSessions,
  inboxSessions,
  navigationRows,
  navigationAnchorRows,
  sort,
  inboxFilterQuery,
  conversationOpen,
  selectedId,
  selectedGroupId,
  selectedInboxRow,
  setSelectedInboxRow,
  view,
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
  sessionInfoAvailable,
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
    conversationOpen,
    selectedId,
    selectedGroupId,
    view,
  ])

  const shownSessionId = selectedSession?.id ?? null
  const shownLaterId =
    selectedSession?.category === 'later' ? selectedSession.id : null
  const firstNavigableId = navigableSessions[0]?.id ?? null
  const lastShown = useRef({
    selectedId,
    sessionId: shownSessionId,
    laterId: null as string | null,
    row: selectedInboxRow,
  })
  // Checked only as a Later session comes to be shown, so that a Merge row that
  // goes away afterwards leaves Later folded.
  useEffect(() => {
    const previous = lastShown.current
    lastShown.current = {
      selectedId,
      sessionId: shownSessionId,
      laterId: shownLaterId,
      row: selectedInboxRow,
    }
    if (shownLaterId === null || shownLaterId === previous.laterId) return
    // An item row sits outside the folded sections, whether the user picks it
    // or the app selects the first row while it shows no session.
    const pickedItemRow =
      selectedInboxRow !== previous.row &&
      selectedInboxRow?.sessionId === shownLaterId &&
      listInboxItems(inboxSessions).some(
        ({ key }) => key === selectedInboxRow.groupId,
      )
    const selectedByApp =
      previous.sessionId === null &&
      previous.selectedId !== selectedId &&
      selectedId === firstNavigableId
    if (!pickedItemRow && !selectedByApp) setLaterExpanded(true)
  }, [
    selectedId,
    shownSessionId,
    shownLaterId,
    selectedInboxRow,
    firstNavigableId,
    inboxSessions,
    setLaterExpanded,
  ])

  useSessionKeyboardNavigation({
    isMobile,
    laterSessionId,
    laterSubmissionInFlight,
    closeLater,
    closeSession: requestCloseSession,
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
    view,
    conversationOpen,
    newSessionMode,
    navigate,
    toggleSessionInfo,
    sessionInfoAvailable,
    focusComposer,
    openNewSession: () => {
      if (newSessionMode === null) openNewSession('form')
    },
  })
}
