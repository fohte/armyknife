import '#components/session-heading.css'

import { ChevronDown } from 'lucide-react'

import { CopySessionIdControl } from '#components/copy-session-id-control'

export const UNTITLED_SESSION_TITLE = 'Untitled session'

export function SessionHeading({
  title,
  sessionId,
  info,
}: {
  title: string
  sessionId?: string
  // Makes the title the button that opens the session info.
  info?: { open: boolean; onToggle: () => void }
}) {
  const text = title || UNTITLED_SESSION_TITLE
  return (
    <div className="session-heading-title-row">
      <h1>
        {info === undefined ? (
          text
        ) : (
          <button
            aria-expanded={info.open}
            aria-haspopup="dialog"
            className="session-heading-info-button"
            title="Session info"
            type="button"
            onClick={info.onToggle}
          >
            <span>{text}</span>
            <ChevronDown aria-hidden="true" size={14} />
          </button>
        )}
      </h1>
      {sessionId === undefined ? null : (
        <CopySessionIdControl sessionId={sessionId} />
      )}
    </div>
  )
}
