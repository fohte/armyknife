import '#components/session-row-actions-sheet.css'
import '#components/session-row.css'

import { Button } from '@fohte/ui/button'
import { X } from 'lucide-react'

import { MobileSheet } from '#components/mobile-sheet'
import { getSessionCloseCopy } from '#session-close-copy'
import { sessionRowStatusClassName } from '#session-row-status'
import type { Session } from '#types'

type SessionRowActionsSheetProps = {
  session: Session
  onCloseSession?: (() => void) | undefined
  onCancel: () => void
}

export function SessionRowActionsSheet({
  session,
  onCloseSession,
  onCancel,
}: SessionRowActionsSheetProps) {
  const state =
    session.category === 'done' ? 'Done' : getSessionCloseCopy(session).state

  return (
    <MobileSheet
      className="session-row-actions-sheet"
      label="Session actions"
      onClose={onCancel}
    >
      <div className="session-row-actions-heading">
        <span
          className={`${sessionRowStatusClassName(session)} session-row-status--confirmation`}
        >
          <span aria-hidden="true" className="session-row-status-mark" />
          <span>{state}</span>
        </span>
        <strong title={session.title}>{session.title}</strong>
      </div>
      <div
        aria-label="Session actions"
        className="session-row-actions-menu"
        role="menu"
      >
        {onCloseSession === undefined ? null : (
          <Button
            type="button"
            variant="plain"
            role="menuitem"
            onClick={onCloseSession}
          >
            <X aria-hidden="true" size={18} />
            {session.category === 'done' ? 'Close' : 'Close session…'}
          </Button>
        )}
      </div>
      <div className="session-row-actions-cancel">
        <Button type="button" variant="plain" onClick={onCancel}>
          Cancel
        </Button>
      </div>
    </MobileSheet>
  )
}
