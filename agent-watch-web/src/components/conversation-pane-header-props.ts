import type {
  OpenInTerminalStatus,
  Session,
  SessionActions,
  VibeMode,
} from '#types'
import type { WorkTypeOption, WorkTypeStatus } from '#work-type-api'

export type ConversationPaneHeaderProps = {
  session: Session
  vibeMode?: VibeMode | undefined
  actions: SessionActions | null
  isMobile: boolean
  sessionInfoOpen: boolean
  openInTerminalStatus: OpenInTerminalStatus
  isToday: boolean
  titleEditing?: boolean
  mobileActionsMenuOpen?: boolean
  pullRequestListTarget?: HTMLElement | null
  worktreePathTooltipOpen?: boolean | undefined
  activityFailed?: boolean
  starredSessionReplied?: boolean
  mobileNavOpen?: boolean
  mergeBandTarget?: HTMLElement | null
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
  onOpenInTerminal: () => void
  onSelectSession: (id: string) => void
  onToggleSessionInfo: () => void
  onOpenTasks?: () => void
  onMergeConfirmationOpenChange?: (open: boolean) => void
  onToggleToday?: (isToday: boolean) => void
  onBack?: () => void
  onOpenNavigation?: () => void
  onLater?: () => void
  onClose?: () => void
  onRestartSession?: (
    sessionId: string,
    mode?: 'immediate' | 'whenIdle',
  ) => undefined | Promise<string | null>
  workTypes?: readonly WorkTypeOption[]
  workTypeStatus?: WorkTypeStatus | null
  skillModifiedAt?: string | null
  workTypePending?: boolean
  onSelectWorkType?: (workType: string | null) => void
}
