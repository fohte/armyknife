import type { ReactNode } from 'react'

import { SessionTaskLinks } from '#components/session-task-links'
import { getSessionTasks } from '#session-task-utils'
import type { Session } from '#types'

type ConversationHeaderContextProps = {
  session: Session
  isMobile?: boolean
  onOpenTasks?: () => void
  onSelectSession?: (id: string) => void
  desktopActions?: ReactNode
}

export function ConversationHeaderContext({
  session,
  isMobile = false,
  onOpenTasks = () => undefined,
  onSelectSession = () => undefined,
  desktopActions,
}: ConversationHeaderContextProps) {
  const linkedTasks = getSessionTasks(session)
  const parent = session.parent

  if (isMobile) {
    const mobileRepoName = session.repo.split('/').at(-1) ?? session.repo

    return (
      <div className="mobile-conversation-context">
        <SessionTaskLinks
          task={session.task}
          tasks={linkedTasks}
          onOpenTasks={onOpenTasks}
        />
        {session.task ? <span aria-hidden="true">·</span> : null}
        <span className="mobile-conversation-repo">{mobileRepoName}</span>
      </div>
    )
  }

  return (
    <div className="conversation-context-line">
      <SessionTaskLinks
        task={session.task}
        tasks={linkedTasks}
        onOpenTasks={onOpenTasks}
      />
      <a
        className="conversation-repo"
        href={`https://github.com/${session.repo}`}
        target="_blank"
        rel="noreferrer"
      >
        {session.repo}
      </a>
      {parent != null ? (
        <a
          className="conversation-parent"
          href={`#${encodeURIComponent(parent.id)}`}
          onClick={(event) => {
            event.preventDefault()
            onSelectSession(parent.id)
          }}
        >
          ↑ Parent: {parent.title ?? 'session'}
        </a>
      ) : null}
      {desktopActions}
    </div>
  )
}
