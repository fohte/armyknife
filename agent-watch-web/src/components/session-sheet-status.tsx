import '#components/session-row.css'

import { getSessionCloseCopy } from '#session-close-copy'
import { sessionRowStatusClassName } from '#session-row-status'
import type { Session } from '#types'

export function SessionSheetStatus({ session }: { session: Session }) {
  return (
    <span
      className={`${sessionRowStatusClassName(session)} session-row-status--confirmation`}
    >
      <span aria-hidden="true" className="session-row-status-mark" />
      <span>
        {session.category === 'done'
          ? 'Done'
          : getSessionCloseCopy(session).state}
      </span>
    </span>
  )
}
