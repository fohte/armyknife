import '#components/agent-watch-nav.css'
import '#components/later-today.css'

import { Button } from '@fohte/ui/button'
import { Chip } from '@fohte/ui/chip'
import { PanelLeftClose, PanelLeftOpen, Plus, Search } from 'lucide-react'

import {
  isAsyncActionFailureStatus,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import type { WorkTypeNavGroup } from '#board-model'
import type { CommandPaletteShortcut } from '#command-palette-shortcut'
import { ActivityButton } from '#components/activity-button'
import { useAgentUsageContext } from '#components/agent-usage-context'
import { QuotaPanel } from '#components/quota-panel'
import { SessionRow } from '#components/session-row'
import { cn } from '#lib/utils'
import type { Session } from '#types'

type View = 'inbox' | 'board'
type AgentWatchNavProps = {
  activeView: View
  paletteShortcut: CommandPaletteShortcut
  needsActionCount: number
  workTypeNavGroups: readonly WorkTypeNavGroup[]
  onViewChange: (view: View) => void
  todaySessions: readonly Session[]
  sessions?: readonly Session[]
  onSelectToday: (id: string) => void
  onSelectSession: (id: string) => void
  onOpenPalette: () => void
  onNewSession?: () => void
  isMobile?: boolean
  inboxCollapsed?: boolean
  onToggleInbox?: () => void
  onCloseNavigation?: () => void
  activityCount?: number
  activityRunning?: boolean
  activityFailed?: boolean
}

export function AgentWatchNav({
  activeView,
  paletteShortcut,
  needsActionCount,
  workTypeNavGroups,
  onViewChange,
  todaySessions,
  sessions = [],
  onSelectToday,
  onSelectSession,
  onOpenPalette,
  onNewSession = () => undefined,
  isMobile = false,
  inboxCollapsed = false,
  onToggleInbox = () => undefined,
  onCloseNavigation,
  activityCount,
  activityRunning,
  activityFailed,
}: AgentWatchNavProps) {
  const { usage, error } = useAgentUsageContext()
  const actionFeedback = useOptionalAsyncActionFeedback()
  const failedActions = actionFeedback?.actions.some((action) =>
    isAsyncActionFailureStatus(action.status),
  )
  const showActivityFailure = activityFailed ?? failedActions ?? false
  const recentSessions = sessions
    .filter((session) => session.lastPromptedAt != null)
    .toSorted(
      (left, right) =>
        Date.parse(right.lastPromptedAt ?? '') -
        Date.parse(left.lastPromptedAt ?? ''),
    )
    .slice(0, 10)

  return (
    <nav className="agent-watch-nav" aria-label="Main navigation">
      <div className="agent-watch-nav-scroll">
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
          {!isMobile ? (
            <button
              aria-label={inboxCollapsed ? 'Show Inbox' : 'Hide Inbox'}
              aria-pressed={inboxCollapsed}
              className={`agent-watch-inbox-toggle${inboxCollapsed ? ' is-active' : ''}`}
              onClick={() => {
                onToggleInbox()
              }}
              title={inboxCollapsed ? 'Show Inbox' : 'Hide Inbox'}
              type="button"
            >
              {inboxCollapsed ? (
                <PanelLeftOpen aria-hidden="true" size={15} />
              ) : (
                <PanelLeftClose aria-hidden="true" size={15} />
              )}
            </button>
          ) : null}
        </div>
        <div className="view-switch" role="group" aria-label="Views">
          <Button
            type="button"
            aria-pressed={activeView === 'inbox'}
            aria-label={
              isMobile && showActivityFailure
                ? 'Inbox, Activity has failed actions'
                : undefined
            }
            variant="plain"
            className={cn(
              'view-switch-button view-switch-inbox-button cursor-pointer',
              activeView === 'inbox' && 'is-active',
            )}
            onClick={() => {
              onViewChange('inbox')
            }}
          >
            <span>Inbox&nbsp;</span>
            {isMobile && showActivityFailure ? (
              <span className="view-switch-inbox-failure" aria-hidden="true" />
            ) : null}
            <Chip data-view-count="" tone="strong">
              {needsActionCount}
            </Chip>
          </Button>
          <Button
            type="button"
            aria-pressed={activeView === 'board'}
            variant="plain"
            className={cn(
              'view-switch-button cursor-pointer',
              activeView === 'board' && 'is-active',
            )}
            onClick={() => {
              onViewChange('board')
            }}
          >
            Board
          </Button>
        </div>
        <section className="today-nav" aria-labelledby="today-nav-title">
          <h2 id="today-nav-title">Starred</h2>
          <ul>
            {todaySessions.map((session) => (
              <li key={session.id}>
                <Button
                  type="button"
                  variant="plain"
                  className="session-row cursor-pointer"
                  aria-label={`Open starred session ${session.title}`}
                  onClick={() => {
                    onSelectToday(session.id)
                  }}
                >
                  <SessionRow session={session} density="compact" />
                </Button>
              </li>
            ))}
          </ul>
        </section>
        {recentSessions.length > 0 ? (
          <section className="recent-nav" aria-labelledby="recent-nav-title">
            <h2 id="recent-nav-title">Recent</h2>
            <ul>
              {recentSessions.map((session) => (
                <li key={session.id}>
                  <Button
                    type="button"
                    variant="plain"
                    className="session-row cursor-pointer"
                    aria-label={`Open ${session.title} recent session`}
                    onClick={() => {
                      onSelectSession(session.id)
                    }}
                  >
                    <SessionRow session={session} density="compact" />
                  </Button>
                </li>
              ))}
            </ul>
          </section>
        ) : null}
        {workTypeNavGroups.map((group, index) => (
          <section
            key={group.label}
            className="work-type-nav"
            aria-labelledby={`work-type-nav-title-${String(index)}`}
          >
            <h2 id={`work-type-nav-title-${String(index)}`}>{group.label}</h2>
            <ul>
              {group.sessions.map((session) => (
                <li key={session.id}>
                  <Button
                    type="button"
                    variant="plain"
                    className="session-row cursor-pointer"
                    aria-label={`Open ${session.title} ${group.label} session in Inbox`}
                    onClick={() => {
                      onSelectSession(session.id)
                    }}
                  >
                    <SessionRow session={session} density="compact" />
                  </Button>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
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
          {...(activityFailed === undefined ? {} : { failed: activityFailed })}
        />
      </div>
      <QuotaPanel
        cliProxyApi={usage?.cliProxyApi ?? null}
        error={error}
        isMobile={isMobile}
        quotas={usage?.quotas ?? null}
      />
    </nav>
  )
}
