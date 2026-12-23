import '#components/agent-watch-nav.css'

import { Button } from '@fohte/ui/button'
import {
  Filter,
  Inbox,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Search,
  SquareKanban,
  X,
} from 'lucide-react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import type { CommandPaletteShortcut } from '#command-palette-shortcut'
import { ActivityButton } from '#components/activity-button'
import { useAgentUsageContext } from '#components/agent-usage-context'
import { NavSessionList } from '#components/nav-session-list'
import { QuotaPanel } from '#components/quota-panel'
import { cn } from '#lib/utils'
import type { SavedInboxView } from '#saved-inbox-views'
import type { Session } from '#types'
import type { NavFolds } from '#use-nav-folds'

type View = 'inbox' | 'board'
type SavedViewNavItem = SavedInboxView & {
  count: number
  countTone: 'needs-action' | 'error' | null
}
type AgentWatchNavProps = {
  activeView: View
  paletteShortcut: CommandPaletteShortcut
  needsActionCount: number
  savedViews: readonly SavedViewNavItem[]
  selectedSavedViewId: string | null
  onViewChange: (view: View) => void
  onSelectSavedView: (id: string) => void
  onDeleteSavedView: (id: string) => void
  sessions: readonly Session[]
  openSession?: Session | undefined
  folds: NavFolds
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
  savedViews,
  selectedSavedViewId,
  onViewChange,
  onSelectSavedView,
  onDeleteSavedView,
  sessions,
  openSession,
  folds,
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
          variant="plain"
          className={cn(
            'view-switch-button cursor-pointer',
            activeView === 'inbox' && 'is-active',
          )}
          onClick={() => {
            onViewChange('inbox')
          }}
        >
          <Inbox aria-hidden="true" />
          <span>Inbox</span>
          <span className="view-switch-count">{needsActionCount}</span>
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
          <SquareKanban aria-hidden="true" />
          <span>Board</span>
        </Button>
      </div>
      <div className="agent-watch-nav-scroll">
        {savedViews.length > 0 ? (
          <section
            className="saved-views-nav"
            aria-labelledby="saved-views-title"
          >
            <h2 id="saved-views-title">VIEWS</h2>
            <ul>
              {savedViews.map((savedView) => (
                <li key={savedView.id} className="saved-view-item">
                  <Button
                    type="button"
                    variant="plain"
                    aria-pressed={selectedSavedViewId === savedView.id}
                    className={cn(
                      'saved-view-link cursor-pointer',
                      selectedSavedViewId === savedView.id && 'is-active',
                    )}
                    onClick={() => {
                      onSelectSavedView(savedView.id)
                    }}
                  >
                    <Filter aria-hidden="true" size={12} />
                    <span className="saved-view-name">{savedView.name}</span>
                    <span
                      className={cn(
                        'saved-view-count',
                        savedView.countTone !== null &&
                          `is-${savedView.countTone}`,
                      )}
                    >
                      {savedView.count}
                    </span>
                  </Button>
                  <Button
                    type="button"
                    variant="plain"
                    aria-label={`Delete ${savedView.name} view`}
                    className="saved-view-delete cursor-pointer"
                    onClick={() => {
                      onDeleteSavedView(savedView.id)
                    }}
                  >
                    <X aria-hidden="true" size={13} />
                  </Button>
                </li>
              ))}
            </ul>
          </section>
        ) : null}
        <NavSessionList
          sessions={sessions}
          openSession={openSession}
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
