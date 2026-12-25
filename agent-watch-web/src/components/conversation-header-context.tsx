import type { ReactNode } from 'react'

import { ConversationRepoLine } from '#components/conversation-repo-line'
import { SessionTaskLinks } from '#components/session-task-links'
import { getSessionTasks } from '#session-task-utils'
import type { Session } from '#types'

type ConversationHeaderContextProps = {
  session: Session
  onOpenTasks?: () => void
  desktopActions?: ReactNode
  worktreePathTooltipOpen?: boolean | undefined
}

export function ConversationHeaderContext({
  session,
  onOpenTasks = () => undefined,
  desktopActions,
  worktreePathTooltipOpen,
}: ConversationHeaderContextProps) {
  return (
    <div className="conversation-context-line">
      <ConversationRepoLine
        session={session}
        worktreePathTooltipOpen={worktreePathTooltipOpen}
      />
      <SessionTaskLinks
        task={session.task}
        tasks={getSessionTasks(session)}
        onOpenTasks={onOpenTasks}
      />
      {desktopActions}
    </div>
  )
}
