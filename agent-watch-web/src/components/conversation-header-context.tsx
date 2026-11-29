import type { ReactNode } from 'react'

import { BranchLabel, RepositoryLabel } from '#components/repository-label'
import { SessionTaskLinks } from '#components/session-task-links'
import { WorktreePathTooltip } from '#components/worktree-path-tooltip'
import { getSessionTasks } from '#session-task-utils'
import type { Session } from '#types'

type ConversationHeaderContextProps = {
  session: Session
  isMobile?: boolean
  onOpenTasks?: () => void
  desktopActions?: ReactNode
  worktreePathTooltipOpen?: boolean | undefined
}

export function ConversationHeaderContext({
  session,
  isMobile = false,
  onOpenTasks = () => undefined,
  desktopActions,
  worktreePathTooltipOpen,
}: ConversationHeaderContextProps) {
  const linkedTasks = getSessionTasks(session)
  const branch = session.branch?.trim() ?? ''
  const repoLine = (
    <div className="conversation-repo-line session-repo-line">
      <a
        className="conversation-repo-link"
        href={`https://github.com/${session.repo}`}
        target="_blank"
        rel="noreferrer"
      >
        <RepositoryLabel repository={session.repo} />
      </a>
      {branch.length > 0 ? (
        <>
          <span className="session-branch-separator" aria-hidden="true">
            ⑂
          </span>
          <WorktreePathTooltip
            path={session.worktreePath}
            repository={session.repo}
            branch={branch}
            open={worktreePathTooltipOpen}
          >
            <BranchLabel
              branch={branch}
              title={session.worktreePath == null ? branch : null}
            />
          </WorktreePathTooltip>
        </>
      ) : null}
    </div>
  )

  if (isMobile) {
    return (
      <div className="mobile-conversation-context">
        {repoLine}
        {session.task ? <span aria-hidden="true">·</span> : null}
        <SessionTaskLinks
          task={session.task}
          tasks={linkedTasks}
          onOpenTasks={onOpenTasks}
          showPriority={false}
        />
      </div>
    )
  }

  return (
    <div className="conversation-context-line">
      {repoLine}
      {session.task ? <span aria-hidden="true">·</span> : null}
      <SessionTaskLinks
        task={session.task}
        tasks={linkedTasks}
        onOpenTasks={onOpenTasks}
      />
      {desktopActions}
    </div>
  )
}
