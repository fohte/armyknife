type ParentSession = { id: string; title: string | null }

export function ConversationParentLink({
  parent,
  isMobile = false,
  onSelectSession,
}: {
  parent: ParentSession | null
  isMobile?: boolean
  onSelectSession: (id: string) => void
}) {
  if (parent === null) return null

  return (
    <a
      className={
        isMobile ? 'mobile-conversation-parent' : 'conversation-parent'
      }
      href={`#${encodeURIComponent(parent.id)}`}
      onClick={(event) => {
        event.preventDefault()
        onSelectSession(parent.id)
      }}
    >
      <span>
        {parent.title === null || parent.title.length === 0
          ? 'Untitled session'
          : parent.title}
      </span>
      <span aria-hidden="true">›</span>
    </a>
  )
}
