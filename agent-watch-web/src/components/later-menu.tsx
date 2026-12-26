import '#components/later-today.css'
import '#components/session-row.css'

import { Button } from '@fohte/ui/button'
import { type RefObject, useRef } from 'react'

import { MobileSheet } from '#components/mobile-sheet'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import {
  LATER_PRESET_OPTIONS,
  type LaterPreset,
  type LaterPresetTimes,
} from '#session-navigation'
import {
  sessionRowStatusClassName,
  sessionRowStatusLabel,
} from '#session-row-status'
import type { Session } from '#types'

type LaterMenuProps = {
  session: Session
  laterTimes: LaterPresetTimes | null
  laterTimesError: boolean
  isSubmitting: boolean
  onSelect: (preset: LaterPreset) => void
  onOpenWaitPalette?: () => void
  waitPaletteTriggerRef?: RefObject<HTMLButtonElement | null>
  onBackNow: () => void
  onClose: () => void
  isMobile?: boolean
}

export function LaterMenu({
  session,
  laterTimes,
  laterTimesError,
  isSubmitting,
  onSelect,
  onOpenWaitPalette,
  waitPaletteTriggerRef,
  onBackNow,
  onClose,
  isMobile = false,
}: LaterMenuProps) {
  const menuRef = useRef<HTMLElement>(null)
  const isLater = session.category === 'later'
  // A session set aside stays gray even when its last run failed.
  const statusClassName = sessionRowStatusClassName(
    isLater ? { category: 'later', kind: null } : session,
  )
  useDismissableLayer(
    !isMobile,
    (open) => {
      if (!open && !isSubmitting) onClose()
    },
    [menuRef],
  )

  const content = (
    <>
      {isMobile ? (
        <>
          <h2>Later</h2>
          <div className="later-menu-mobile-session">
            <span
              className={`${statusClassName} session-row-status--confirmation`}
            >
              <span aria-hidden="true" className="session-row-status-mark" />
              <span>{isLater ? 'Later' : sessionRowStatusLabel(session)}</span>
            </span>
            <span
              className="later-menu-mobile-session-title"
              title={session.title}
            >
              {session.title}
            </span>
          </div>
        </>
      ) : (
        <p className="later-menu-title">
          Later:{' '}
          <span className="later-menu-session-title">{session.title}</span>
        </p>
      )}
      <div
        className="later-menu-options"
        aria-label={isMobile ? 'Bring it back' : undefined}
        role={isMobile ? 'menu' : undefined}
      >
        {LATER_PRESET_OPTIONS.map((option) => (
          <Button
            key={option.preset}
            type="button"
            variant="plain"
            role="menuitem"
            disabled={
              isSubmitting ||
              laterTimes === null ||
              (option.preset !== 'until_it_changes' &&
                laterTimes[option.preset].deadline === null)
            }
            className="later-menu-option cursor-pointer"
            onClick={() => {
              onSelect(option.preset)
            }}
          >
            <span>{option.label}</span>
            <span className="later-menu-when">
              {laterTimes?.[option.preset].when ??
                (laterTimesError ? 'Unavailable' : 'Loading…')}
            </span>
            {isMobile ? null : <kbd>{option.key}</kbd>}
          </Button>
        ))}
        <div className="later-menu-divider" aria-hidden="true" />
        <Button
          ref={waitPaletteTriggerRef}
          type="button"
          variant="plain"
          role="menuitem"
          aria-haspopup="dialog"
          disabled={isSubmitting}
          className="later-menu-option later-menu-until cursor-pointer"
          onClick={() => onOpenWaitPalette?.()}
        >
          <span className="later-menu-until-label">
            <span>Until something else is done…</span>
            <span className="later-menu-until-description">
              A tq task, issue, PR or session
            </span>
          </span>
          {isMobile ? (
            <span className="later-menu-until-chevron" aria-hidden="true">
              ›
            </span>
          ) : (
            <kbd>6</kbd>
          )}
        </Button>
      </div>
      {isLater ? (
        <div className="later-menu-divider" aria-hidden="true" />
      ) : null}
      {laterTimesError ? (
        <p className="later-menu-error" role="alert">
          Could not load return times.
        </p>
      ) : null}
      {isLater ? (
        <Button
          type="button"
          variant="plain"
          role="menuitem"
          aria-label={`Back now: ${session.title}`}
          disabled={isSubmitting}
          className="later-menu-option later-menu-reset cursor-pointer"
          onClick={onBackNow}
        >
          Back now
        </Button>
      ) : null}
      <div className="later-menu-divider" aria-hidden="true" />
      <p className="later-menu-note">
        New activity in the session also brings it back.
      </p>
      {isMobile ? (
        <Button
          type="button"
          variant="plain"
          className="later-menu-cancel"
          disabled={isSubmitting}
          onClick={onClose}
        >
          Cancel
        </Button>
      ) : null}
    </>
  )

  if (isMobile) {
    return (
      <MobileSheet
        canDismiss={!isSubmitting}
        className="later-menu--mobile"
        focusContainer
        label="Later"
        onClose={onClose}
      >
        {content}
      </MobileSheet>
    )
  }

  return (
    <div className="later-menu-overlay">
      <section
        aria-label={`Later: ${session.title}`}
        className="later-menu"
        role="menu"
        ref={menuRef}
      >
        {content}
      </section>
    </div>
  )
}
