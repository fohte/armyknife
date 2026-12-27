import '#components/mobile-navigation-actions.css'

import { Menu, Plus, Search } from 'lucide-react'

import { mobileNavigationNotice } from '#mobile-navigation-notice'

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
  const notice = mobileNavigationNotice(activityFailed, starredSessionReplied)

  return (
    <div className="mobile-nav-actions">
      <button
        aria-label={notice.label}
        className="mobile-nav-action"
        onClick={onOpenNavigation}
        type="button"
      >
        <Menu aria-hidden="true" size={19} />
        {notice.mark === undefined ? null : (
          <span className={`mobile-nav-${notice.mark}`} aria-hidden="true" />
        )}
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
