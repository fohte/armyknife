import type { ReferenceState } from '#components/reference-icon'
import { sessionRowStatusLabel } from '#session-row-status'
import type { SessionLinkTarget } from '#types'

export const sessionBubbleIcon =
  'M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z'

const workingIcon = `${sessionBubbleIcon}M8 10h.01M12 10h.01M16 10h.01`
const questionIcon = `${sessionBubbleIcon}M10 7.5a2.2 2.2 0 1 1 3 2c-.7.3-1 .7-1 1.2M12 13.5h.01`
const errorIcon = `${sessionBubbleIcon}M12 6.5v4M12 13.5h.01`
const closedIcon = `${sessionBubbleIcon}M9.5 7.5l5 5M14.5 7.5l-5 5`

// Names a session that has no title, or whose title is not known.
export const shortSessionId = (id: string) => id.slice(0, 8)

export const closedSessionState: ReferenceState = {
  icon: closedIcon,
  color: 'var(--aw-color-neutral)',
  label: 'Closed',
}

// For a session whose lookup is running or has failed.
export const unknownSessionState: ReferenceState = {
  icon: sessionBubbleIcon,
  color: 'var(--aw-color-neutral)',
  label: 'Session',
}

export function sessionReferenceState({
  category,
  kind,
}: Pick<SessionLinkTarget, 'category' | 'kind'>): ReferenceState {
  // Follows the session list, which ignores the kind of a working, waiting or
  // done session.
  const label = sessionRowStatusLabel({
    category: category ?? '',
    kind: kind ?? null,
  })
  switch (label) {
    case 'Working':
      return { icon: workingIcon, color: 'var(--aw-color-working)', label }
    case 'Question':
    case 'Approve':
    case 'Review':
    case 'Plan':
    case 'Proposal':
      return { icon: questionIcon, color: 'var(--aw-color-warning)', label }
    case 'Error':
      return { icon: errorIcon, color: 'var(--aw-color-error)', label }
    default:
      return {
        icon: sessionBubbleIcon,
        color: 'var(--aw-color-neutral)',
        label,
      }
  }
}
