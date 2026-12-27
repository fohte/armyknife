import '#components/agent-watch-nav.css'

import { Button } from '@fohte/ui/button'
import { Inbox, Plus, Search } from 'lucide-react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import type { CommandPaletteShortcut } from '#command-palette-shortcut'
import { ActivityButton } from '#components/activity-button'
import { useAgentUsageContext } from '#components/agent-usage-context'
import { NavSessionList } from '#components/nav-session-list'
import { QuotaPanel } from '#components/quota-panel'
import { cn } from '#lib/utils'
import type { Session } from '#types'
import type { NavFolds } from '#use-nav-folds'

type AgentWatchNavProps = {
  // False on a desktop while a conversation or new session form takes the whole
  // width.
  inboxActive: boolean
  paletteShortcut: CommandPaletteShortcut
  inboxItemCount: number
  onOpenInbox: () => void
  sessions: readonly Session[]
  openSession?: Session | undefined
  unopenedStarredReplySessionIds?: ReadonlySet<string> | undefined
  folds: NavFolds
  onSelectSession: (id: string) => void
  onOpenPalette: () => void
  onNewSession?: () => void
  isMobile?: boolean
  onCloseNavigation?: () => void
  activityCount?: number
  activityRunning?: boolean
  activityFailed?: boolean
}

export function AgentWatchNav({
  inboxActive,
  paletteShortcut,
  inboxItemCount,
  onOpenInbox,
  sessions,
  openSession,
  unopenedStarredReplySessionIds,
  folds,
  onSelectSession,
  onOpenPalette,
  onNewSession = () => undefined,
  isMobile = false,
  onCloseNavigation,
  activityCount,
  activityRunning,
  activityFailed,
}: AgentWatchNavProps) {
  const { usage, error } = useAgentUsageContext()
  const actionFeedback = useOptionalAsyncActionFeedback()

  return (
    <nav
      className="agent-watch-nav"
      aria-label="Main navigation"
      data-mobile={isMobile ? 'true' : undefined}
    >
      <div className="brand-row">
        <span className="brand-mark" aria-hidden="true">
          &gt;
        </span>
        <span className="brand-name">agent watch</span>
        {!isMobile ? (
          <button
            aria-label="New session"
            className="agent-watch-new-session"
            onClick={() => {
              onNewSession()
            }}
            title="New session"
            type="button"
          >
            <Plus aria-hidden="true" size={15} />
          </button>
        ) : null}
        {!isMobile ? (
          <button
            aria-label={`Jump to with ${paletteShortcut.ariaLabel}`}
            className="agent-watch-command agent-watch-command-key"
            onClick={onOpenPalette}
            type="button"
          >
            <Search aria-hidden="true" size={13} />
            <span>{paletteShortcut.label}</span>
          </button>
        ) : null}
      </div>
      <div className="view-switch" role="group" aria-label="Views">
        <Button
          type="button"
          aria-pressed={inboxActive}
          variant="plain"
          className={cn(
            'view-switch-button cursor-pointer',
            inboxActive && 'is-active',
          )}
          onClick={onOpenInbox}
        >
          <Inbox aria-hidden="true" />
          <span>Inbox</span>
          <span className="view-switch-count">{inboxItemCount}</span>
        </Button>
      </div>
      <div className="agent-watch-nav-scroll">
        <NavSessionList
          sessions={sessions}
          openSession={openSession}
          unopenedStarredReplySessionIds={unopenedStarredReplySessionIds}
          folds={folds}
          onSelectSession={onSelectSession}
        />
      </div>
      <div className="agent-watch-nav-footer">
        <div className="agent-watch-nav-activity">
          <ActivityButton
            drawer={isMobile}
            {...(activityRunning === undefined
              ? {}
              : { isRunning: activityRunning })}
            onOpenActivity={(anchor) => {
              if (isMobile) onCloseNavigation?.()
              actionFeedback?.openActivity(undefined, anchor)
            }}
            {...(activityCount === undefined ? {} : { activityCount })}
            {...(activityFailed === undefined
              ? {}
              : { failed: activityFailed })}
          />
        </div>
        <QuotaPanel
          cliProxyApi={usage?.cliProxyApi ?? null}
          error={error}
          isMobile={isMobile}
          quotas={usage?.quotas ?? null}
        />
      </div>
    </nav>
  )
}
