import type { ReactNode } from 'react'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import type {
  PendingPermissionActions,
  PermissionRequestIdentity,
} from '#components/permission-card'
import type { ReviewDocumentSummariesState } from '#components/review-document-summary'
import type { SessionInfoDotGroup } from '#components/session-info-dot-groups'
import type { SessionViewTab } from '#components/session-view-tabs'
import type { ConversationKeyboard } from '#components/use-conversation-keyboard'
import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'
import type { OwnMessageSource } from '#components/use-own-message-move'
import type {
  BackgroundTask,
  ChatItem,
  OpenInTerminalStatus,
  PendingCard,
  RewindMode,
  Session,
  SessionActions,
  SkillSuggestion,
  VibeMode,
} from '#types'
import type { WorkTypeOption, WorkTypeStatus } from '#work-type-api'

export type ConversationPaneViewProps = {
  session: Session
  vibeMode?: VibeMode | undefined
  sessions?: readonly Session[]
  messages: readonly ChatItem[]
  pendingDescendantCards?: readonly PendingCard[]
  pendingCardOperationKeys?: readonly string[]
  requestedCardKey?: string | null
  // Stands for the focused phone field, for states that need the keyboard up.
  defaultTypingIn?: ConversationKeyboard
  // Stands for a phone conversation scrolled down, which hides the bars.
  defaultReading?: boolean
  onRequestedCardKeyHandled?: () => void
  newerMessages?: readonly ChatItem[]
  newerMessageImageSources?:
    Record<string, Record<string, string | null>> | undefined
  newerStart?: number
  latestStart?: number
  linkedWindowMessages?: readonly ChatItem[]
  linkedWindowStart?: number
  linkedWindowEpoch?: string | undefined
  linkedWindowOlderCursor?: string | undefined
  linkedWindowMessageImageSources?:
    Record<string, Record<string, string | null>> | undefined
  gapLoading?: boolean
  gapLoadingCount?: number
  onLoadNewer?: () => void
  linkedWindow?: boolean
  onBackToLatest?: () => void
  linkedMessage?: LinkedConversationMessage | null
  ownMessageSource?: OwnMessageSource
  linkedMessageMissing?: boolean
  onDismissLinkedMessageMissing?: () => void
  linkedMessageLookupPending?: boolean
  linkedMessageLookupFailed?: boolean
  messageImageSources?: Record<string, Record<string, string | null>>
  start?: number
  epoch?: string | undefined
  olderCursor?: string | undefined
  loadingOlder?: boolean
  onLoadOlder?: () => void
  onPruneOldMessages?: () => void
  backgroundTasks?: readonly BackgroundTask[]
  skills?: readonly SkillSuggestion[]
  actions: SessionActions | null
  actionsReady?: boolean
  actionsSettled?: boolean
  isResuming?: boolean
  pendingPermissionActions?: PendingPermissionActions | undefined
  openInTerminalStatus?: OpenInTerminalStatus
  loading: boolean
  sending?: boolean
  interruptPending?: boolean
  error: string | null
  onClearError?: () => void
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
    permissionIdentity?: PermissionRequestIdentity,
    targetSessionId?: string,
  ) => Promise<boolean>
  onRefresh?: () => Promise<void>
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
  onRewind?: (
    messageId: string,
    mode: RewindMode,
    draft: string,
    messageTimestamp?: string,
  ) => Promise<boolean>
  onOpenInTerminal?: () => void
  onSelectSession: (id: string) => void
  onOpenSessionTab?: (sessionId: string, tabId: string) => void
  onReviewInCrit?: () => void
  onOpenDrafts?: () => void
  reviewDocumentSummaries?: ReviewDocumentSummariesState | null
  isMobile?: boolean
  sessionInfoOpen?: boolean
  sessionInfoDotGroups?: readonly SessionInfoDotGroup[]
  sessionInfo?: ReactNode
  pullRequestListTarget?: HTMLElement | null
  sessionTabs?: readonly SessionViewTab[]
  activeSessionTabId?: string
  visitedSessionTabIds?: ReadonlySet<string>
  sessionTabPanels?: readonly { id: string; content: ReactNode }[]
  onSessionTabChange?: (id: string) => void
  mobileUpdateNotice?: ReactNode
  onToggleSessionInfo?: () => void
  onOpenTasks?: () => void
  fileDropActive?: boolean
  onBack?: () => void
  onOpenNavigation?: () => void
  mobileNavOpen?: boolean
  starredSessionReplied?: boolean
  onLater?: () => void
  onClose?: () => void
  onRestartSession?: (
    sessionId: string,
    mode?: 'immediate' | 'whenIdle',
  ) => undefined | Promise<string | null>
  isToday?: boolean
  onToggleToday?: (isToday: boolean) => void
  composerFocusRequestId?: number | null
  onComposerFocusRequestHandled?: (requestId: number) => void
  onRetryStuckResume?: () => Promise<boolean>
  retryPending?: boolean
  sessionRefreshKey?: number
  workTypes?: readonly WorkTypeOption[]
  workTypeStatus?: WorkTypeStatus | null
  skillModifiedAt?: string | null
  workTypePending?: boolean
  onSelectWorkType?: (workType: string | null) => void
}
