import type { Dispatch, SetStateAction } from 'react'

import type { BoardProject } from '#board-model'
import type { PaletteItem } from '#command-palette-model'
import type { CommandPaletteShortcut } from '#command-palette-shortcut'
import type { SessionTabReference } from '#components/session-view-tabs'
import type { SavedWait } from '#components/wait-condition-text'
import type { InboxItem } from '#inbox-items'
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
import type { InboxItemPaneState } from '#use-inbox-item-pane'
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
  // The row the list highlights.
  listSelection: {
    selectedId: string | null
    selectedGroupId: string | null
    // A settled item the list keeps a row for.
    settledRow?: InboxItem
  }
  itemPane: InboxItemPaneState | null
  messageId: string | null
  linkedMessageRequestId: number
  selectedSession: Session | undefined
  showMobileConversation: boolean
  conversationOpen: boolean
  newSessionMode: 'form' | 'palette' | null
  mobileNavOpen: boolean
  sessions: readonly Session[]
  inboxSessions: readonly Session[]
  sessionRefreshRevisions: ReadonlyMap<string, number>
  sessionsReceivedAt: number
  loaded: boolean
  error: string | null
  inboxFilterQuery: string
  inboxSort: InboxSort
  inboxSortStorageAvailable: boolean
  laterExpanded: boolean
  collapsedLaterGroupIds: ReadonlySet<string>
  doneExpanded: boolean
  sessionInfoOpen: boolean
  sessionTabRequest: SessionTabReference | null
  pendingLaunch: PendingLaunchView | null
  projects: readonly BoardProject[]
  focusedProjectName: string | null
  hideQuietProjects: boolean
  inboxItemCount: number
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
  setLaterExpanded: Dispatch<SetStateAction<boolean>>
  setSelectedInboxRow: (
    row: {
      sessionId: string
      groupId: string | null
    } | null,
  ) => void
  toggleLaterGroup: (groupId: string) => void
  setDoneExpanded: Dispatch<SetStateAction<boolean>>
  setMobileNavOpen: Dispatch<SetStateAction<boolean>>
  setSessionInfoOpen: Dispatch<SetStateAction<boolean>>
  setSessionTabRequest: Dispatch<SetStateAction<SessionTabReference | null>>
  onStart: (request: LaunchSessionRequest) => void
  setHideQuietProjects: Dispatch<SetStateAction<boolean>>
  setCommandPaletteOpen: Dispatch<SetStateAction<boolean>>
  setFocusedProjectName: Dispatch<SetStateAction<string | null>>
  toggleSessionInfo: () => void
  toggleToday: (id: string, isToday: boolean) => void
  selectInboxSavedView: (id: string) => void
  openSessionFromNavigation: (id: string) => void
  openMessageFromNavigation: (sessionId: string, messageId: string) => void
  openMobilePalette: () => void
  openNewSession: (mode: 'form' | 'palette') => void
  closeNewSession: () => void
  openConversation: (id: string) => void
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
  submitWaitForTargets: (targets: readonly string[], saved: SavedWait) => void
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
  changeRestartAllUpdateToLatestModel: (updateToLatestModel: boolean) => void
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
