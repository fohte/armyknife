import '#components/mobile-navigation-actions.css'

import { Menu, Plus, Search } from 'lucide-react'

type MobileNavigationActionsProps = {
  activityFailed?: boolean
  starredSessionReplied?: boolean
  onOpenNavigation: () => void
  onOpenPalette: () => void
  onNewSession?: () => void
}

export function MobileNavigationActions({
  activityFailed = false,
  starredSessionReplied = false,
  onOpenNavigation,
  onOpenPalette,
  onNewSession = () => undefined,
}: MobileNavigationActionsProps) {
  return (
    <div className="mobile-nav-actions">
      <button
        aria-label={
          activityFailed
            ? 'Open navigation, Activity has a failure'
            : starredSessionReplied
              ? 'Open navigation, a starred session replied'
              : 'Open navigation'
        }
        className="mobile-nav-action"
        onClick={onOpenNavigation}
        type="button"
      >
        <Menu aria-hidden="true" size={19} />
        {activityFailed || starredSessionReplied ? (
          <span
            className={
              activityFailed ? 'mobile-nav-failure' : 'mobile-nav-replied'
            }
            aria-hidden="true"
          />
        ) : null}
      </button>
      <button
        aria-label="New session"
        className="mobile-nav-action"
        onClick={() => {
          onNewSession()
        }}
        type="button"
      >
        <Plus aria-hidden="true" size={18} />
      </button>
      <button
        aria-label="Open command palette"
        className="mobile-nav-action"
        onClick={onOpenPalette}
        type="button"
      >
        <Search aria-hidden="true" size={18} />
      </button>
    </div>
  )
}
