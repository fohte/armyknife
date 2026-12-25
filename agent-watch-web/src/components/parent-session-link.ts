import type { MouseEvent } from 'react'

import { UNTITLED_SESSION_TITLE } from '#components/session-heading'

export function parentSessionLink(
  parent: { id: string; title: string | null },
  onSelectSession: (id: string) => void,
) {
  const title =
    parent.title === null || parent.title === ''
      ? UNTITLED_SESSION_TITLE
      : parent.title
  return {
    title,
    linkProps: {
      href: `#${encodeURIComponent(parent.id)}`,
      'aria-label': `Parent session: ${title}`,
      onClick: (event: MouseEvent) => {
        event.preventDefault()
        onSelectSession(parent.id)
      },
    },
  }
}
