import type {
  BackgroundTask,
  OpenInTerminalStatus,
  Session,
  SessionActions,
  VibeMode,
} from '#types'
import type { WorkTypeOption, WorkTypeStatus } from '#work-type-api'

export type ConversationPaneHeaderProps = {
  session: Session
  timelineIndex?: number
  vibeMode?: VibeMode | undefined
  actions: SessionActions | null
  isMobile: boolean
  statusPanelOpen: boolean
  backgroundTasks: readonly BackgroundTask[]
  openInTerminalStatus: OpenInTerminalStatus
  isToday: boolean
  titleEditing?: boolean
  mobileActionsMenuOpen?: boolean
  pullRequestsOpen?: boolean
  pullRequestListTarget?: HTMLElement | null
  worktreePathTooltipOpen?: boolean | undefined
  activityFailed?: boolean
  mobileNavOpen?: boolean
  mergeBandTarget?: HTMLElement | null
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
  onOpenInTerminal: () => void
  onSelectSession: (id: string) => void
  onToggleStatusPanel: () => void
  onOpenTasks?: () => void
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
