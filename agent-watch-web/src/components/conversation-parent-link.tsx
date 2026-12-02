import { UNTITLED_SESSION_TITLE } from '#components/session-heading'

type ParentSession = { id: string; title: string | null }

export function ConversationParentLink({
  parent,
  isMobile = false,
  onSelectSession,
  ariaLabel,
}: {
  parent: ParentSession | null
  isMobile?: boolean
  onSelectSession: (id: string) => void
  ariaLabel?: string
}) {
  if (parent === null) return null
  const title =
    parent.title === null || parent.title.length === 0
      ? UNTITLED_SESSION_TITLE
      : parent.title

  return (
    <a
      className={
        isMobile ? 'mobile-conversation-parent' : 'conversation-parent'
      }
      href={`#${encodeURIComponent(parent.id)}`}
      title={title}
      aria-label={ariaLabel ?? `Parent session: ${title}`}
      onClick={(event) => {
        event.preventDefault()
        onSelectSession(parent.id)
      }}
    >
      <span>{title}</span>
      <span aria-hidden="true">›</span>
    </a>
  )
}
