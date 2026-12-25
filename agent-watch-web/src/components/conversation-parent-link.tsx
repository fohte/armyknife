import { parentSessionLink } from '#components/parent-session-link'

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
  const { title, linkProps } = parentSessionLink(parent, onSelectSession)

  return (
    <a
      {...linkProps}
      className={
        isMobile ? 'mobile-conversation-parent' : 'conversation-parent'
      }
      title={title}
      aria-label={ariaLabel ?? linkProps['aria-label']}
    >
      <span>{title}</span>
      <span aria-hidden="true">›</span>
    </a>
  )
}
