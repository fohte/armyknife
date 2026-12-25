import '#components/mobile-navigation-actions.css'

import { Menu, Plus, Search } from 'lucide-react'

type MobileNavigationActionsProps = {
  activityFailed?: boolean
  onOpenNavigation: () => void
  onOpenPalette: () => void
  onNewSession?: () => void
}

export function MobileNavigationActions({
  activityFailed = false,
  onOpenNavigation,
  onOpenPalette,
  onNewSession = () => undefined,
}: MobileNavigationActionsProps) {
  return (
    <div className="mobile-nav-actions">
      <button
        aria-label={
          activityFailed
            ? 'Open navigation, Activity has failed actions'
            : 'Open navigation'
        }
        className="mobile-nav-action"
        onClick={onOpenNavigation}
        type="button"
      >
        <Menu aria-hidden="true" size={19} />
        {activityFailed ? (
          <span className="mobile-nav-failure" aria-hidden="true" />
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
