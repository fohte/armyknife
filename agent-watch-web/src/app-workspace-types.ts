import type { Dispatch, SetStateAction } from 'react'

import type { BoardProject, WorkTypeNavGroup } from '#board-model'
import type { PaletteItem } from '#command-palette-model'
import type { CommandPaletteShortcut } from '#command-palette-shortcut'
import type { InboxSort } from '#inbox-sort'
import type { LaunchSessionRequest } from '#new-session-api'
import type {
  RestartAllDialogState,
  RestartAllEngine,
} from '#restart-all-types'
import type { useSessionHistory } from '#session-history'
import type { LaterPreset, LaterPresetTimes } from '#session-navigation'
import type { SessionOperation } from '#session-operations'
import type { Session } from '#types'
import type { useNewSession } from '#use-new-session'
import type { useSavedInboxViews } from '#use-saved-inbox-views'
import type { SessionDiscardConfirmationState } from '#use-session-close'
import type { PendingLaunchView } from '#use-session-launch'
import type { WaitPaletteState } from '#use-wait-palette'

type AppWorkspaceState = {
  isMobile: boolean
  view: 'inbox' | 'board'
  selectedId: string | null
  selectedGroupId: string | null
  selectedVisibleGroupId: string | null
  messageId: string | null
  linkedMessageRequestId: number
  selectedSession: Session | undefined
  showMobileConversation: boolean
  newSessionMode: 'form' | 'palette' | null
  mobileNavOpen: boolean
  inboxCollapsed: boolean
  sessions: readonly Session[]
  inboxSessions: readonly Session[]
  todaySessions: readonly Session[]
  sessionRefreshRevisions: ReadonlyMap<string, number>
  sessionsReceivedAt: number
  loaded: boolean
  error: string | null
  inboxFilterQuery: string
  inboxSort: InboxSort
  inboxSortStorageAvailable: boolean
  showAllInProgress: boolean
  showAllWaiting: boolean
  laterExpanded: boolean
  collapsedLaterGroupIds: ReadonlySet<string>
  inProgressExpanded: boolean
  waitingExpanded: boolean
  doneExpanded: boolean
  statusPanelOpen: boolean
  activeSessionView: { sessionId: string; tabId: string } | null
  sessionTabRequest: { sessionId: string; tabId: string } | null
  pendingLaunch: PendingLaunchView | null
  projects: readonly BoardProject[]
  focusedProjectName: string | null
  hideQuietProjects: boolean
  workTypeNavGroups: readonly WorkTypeNavGroup[]
  needsActionCount: number
  composerFocusRequest: { sessionId: string; requestId: number } | null
  laterSession: Session | undefined
  waitPaletteOpen: boolean
  waitPalette: WaitPaletteState
  waitPaletteSubmissionError: string | null
  laterTimes: LaterPresetTimes | null
  laterTimesError: boolean
  laterMutationPending: boolean
  commandPaletteOpen: boolean
  recentSessionIds: readonly string[]
  pendingFocusSessionId: string | null
  closeConfirmationSession: Session | undefined
  closeConfirmationChildren: readonly Session[]
  discardConfirmation: SessionDiscardConfirmationState | undefined
  restartAllDialogState: RestartAllDialogState | null
}

type AppWorkspaceActions = {
  setInboxFilterQuery: Dispatch<SetStateAction<string>>
  setInboxSort: (sort: InboxSort) => void
  setShowAllInProgress: Dispatch<SetStateAction<boolean>>
  setShowAllWaiting: Dispatch<SetStateAction<boolean>>
  setLaterExpanded: Dispatch<SetStateAction<boolean>>
  setSelectedInboxRow: (
    row: {
      sessionId: string
      groupId: string | null
    } | null,
  ) => void
  toggleLaterGroup: (groupId: string) => void
  setInProgressExpanded: Dispatch<SetStateAction<boolean>>
  setWaitingExpanded: Dispatch<SetStateAction<boolean>>
  setDoneExpanded: Dispatch<SetStateAction<boolean>>
  setMobileNavOpen: Dispatch<SetStateAction<boolean>>
  setStatusPanelOpen: Dispatch<SetStateAction<boolean>>
  setActiveSessionView: Dispatch<
    SetStateAction<{ sessionId: string; tabId: string } | null>
  >
  setSessionTabRequest: Dispatch<
    SetStateAction<{ sessionId: string; tabId: string } | null>
  >
  onStart: (request: LaunchSessionRequest) => void
  setHideQuietProjects: Dispatch<SetStateAction<boolean>>
  setCommandPaletteOpen: Dispatch<SetStateAction<boolean>>
  setFocusedProjectName: Dispatch<SetStateAction<string | null>>
  toggleInbox: () => void
  toggleStatusPanel: () => void
  toggleToday: (id: string, isToday: boolean) => void
  selectInboxSavedView: (id: string) => void
  selectSavedViewFromNavigation: (id: string) => void
  openSessionFromNavigation: (id: string) => void
  openMessageFromNavigation: (sessionId: string, messageId: string) => void
  openMobilePalette: () => void
  openNewSession: (mode: 'form' | 'palette') => void
  closeNewSession: () => void
  switchFromNewSessionToSession: (id: string, openConversation: boolean) => void
  openConversation: (id: string) => void
  openTodaySession: (id: string) => void
  openSessionInInbox: (id: string) => void
  closeDoneSessions: (sessions: readonly Session[]) => void
  closeDoneSession: (id: string, keepWorktree?: boolean) => void
  requestCloseSession: (id: string) => void
  cancelCloseConfirmation: () => void
  confirmCloseSession: (id: string, closeChildren: boolean) => void
  cancelDiscardConfirmation: () => void
  confirmDiscardChanges: () => void
  onLater: (id: string) => void
  closeLater: () => void
  closeWaitPalette: () => void
  laterSubmissionInFlight: { current: boolean }
  submitLater: (id: string, preset: LaterPreset) => void
  submitBackNow: (id: string) => void
  openWaitPalette: (id: string) => void
  submitWaitForTargets: (targets: readonly string[]) => void
  dispatchSessionOperation: (operation: SessionOperation) => void
  restartSession: (
    sessionId: string,
    mode?: 'immediate' | 'whenIdle',
    reportErrorGlobally?: boolean,
  ) => Promise<string | null>
  selectSession: (id: string) => void
  orderedSessions: readonly Session[]
  onBack: () => void
  onComposerFocusRequestHandled: (requestId: number) => void
  focusSession: (id: string) => unknown
  runPaletteCommand: (
    command: Extract<PaletteItem, { type: 'command' }>,
  ) => unknown
  cancelRestartAllDialog: () => void
  changeRestartAllEngine: (engine: RestartAllEngine) => Promise<void>
  confirmRestartAll: () => void
  navigate: ReturnType<typeof useSessionHistory>['navigate']
  clearLinkedMessage: () => void
  closeMobileNav: () => void
  dismissUpdateNotice: (version: string) => void
}

export type AppWorkspaceProps = {
  state: AppWorkspaceState
  actions: AppWorkspaceActions
  updateNoticeVersion: string | null
  savedViews: ReturnType<typeof useSavedInboxViews>
  newSession: ReturnType<typeof useNewSession>
  paletteShortcut: CommandPaletteShortcut
}
