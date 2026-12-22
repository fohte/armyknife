import '#components/session-close-confirmation.css'

import { useState } from 'react'

import { ConfirmDialog } from '#components/confirm-dialog'
import { getSessionCloseCopy } from '#session-close-copy'
import type { Session } from '#types'

type SessionCloseConfirmationProps = {
  session: Session
  children?: readonly Session[]
  mobile?: boolean
  onCancel: () => void
  onConfirm: (closeChildren: boolean) => void
}

export function SessionCloseConfirmation({
  session,
  children = [],
  mobile = false,
  onCancel,
  onConfirm,
}: SessionCloseConfirmationProps) {
  const copy = getSessionCloseCopy(session)
  const [closeChildren, setCloseChildren] = useState<boolean | null>(null)

  return (
    <ConfirmDialog
      className="session-close-confirmation"
      title={copy.title}
      description={copy.description}
      confirmLabel={copy.confirmLabel}
      confirmDisabled={children.length > 0 && closeChildren === null}
      confirmVariant="danger"
      mobile={mobile}
      trapFocus={mobile}
      onCancel={onCancel}
      onConfirm={() => {
        onConfirm(closeChildren === true)
      }}
    >
      <div className="session-close-confirmation-session">
        <span>{copy.state}</span>
        <strong title={session.title}>{session.title}</strong>
      </div>
      {children.length === 0 ? null : (
        <fieldset className="session-close-confirmation-children">
          <legend>Living child sessions</legend>
          <ul>
            {children.map((child) => (
              <li key={child.id}>
                <strong title={child.title}>{child.title}</strong>
                <span>{child.category.replaceAll('_', ' ')}</span>
              </li>
            ))}
          </ul>
          <label>
            <input
              checked={closeChildren === true}
              name="session-close-children"
              onChange={() => {
                setCloseChildren(true)
              }}
              type="radio"
            />
            Close these sessions and their children too
          </label>
          <label>
            <input
              checked={closeChildren === false}
              name="session-close-children"
              onChange={() => {
                setCloseChildren(false)
              }}
              type="radio"
            />
            Leave them running
          </label>
        </fieldset>
      )}
      <p className="session-close-confirmation-shortcuts">
        ↵ {copy.confirmLabel} · Esc Cancel
      </p>
    </ConfirmDialog>
  )
}
