import '#components/conversation-pane-view.css'

import { BranchLabel, RepositoryLabel } from '#components/repository-label'
import { WorktreePathTooltip } from '#components/worktree-path-tooltip'
import type { Session } from '#types'

export function ConversationRepoLine({
  session,
  worktreePathTooltipOpen,
}: {
  session: Pick<Session, 'repo' | 'branch' | 'worktreePath'>
  worktreePathTooltipOpen?: boolean | undefined
}) {
  const branch = session.branch?.trim() ?? ''
  return (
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
}
