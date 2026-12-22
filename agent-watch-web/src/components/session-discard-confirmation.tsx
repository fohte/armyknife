import '#components/session-discard-confirmation.css'

import { useId, useState } from 'react'

import { ConfirmDialog } from '#components/confirm-dialog'

type DiscardFileChange = {
  status: 'M' | 'A' | 'D' | 'R' | '??'
  path: string
  isNew?: boolean
}

type DiscardCommit = {
  sha: string
  subject: string
  isNew?: boolean
}

type SessionDiscardConfirmationProps = {
  sessionName: string
  worktrees: readonly {
    sessionId: string
    sessionName: string
    branchName: string | null
    worktreePath: string
    changes: readonly DiscardFileChange[]
    commits: readonly DiscardCommit[]
  }[]
  defaultExpandedChanges?: boolean
  defaultExpandedCommits?: boolean
  reviewAgain?: boolean
  mobile?: boolean
  onCancel: () => void
  onDiscard: () => void
}

const ITEMS_PER_SECTION = 5

function formatCount(count: number, singular: string, plural: string) {
  return `${String(count)} ${count === 1 ? singular : plural}`
}

function formatNewItems(fileCount: number, commitCount: number) {
  return [
    fileCount > 0 ? formatCount(fileCount, 'new file', 'new files') : null,
    commitCount > 0
      ? formatCount(commitCount, 'new commit', 'new commits')
      : null,
  ]
    .filter((item) => item !== null)
    .join(' and ')
}

function ordered<T extends { isNew?: boolean }>(items: readonly T[]) {
  return [
    ...items.filter((item) => item.isNew === true),
    ...items.filter((item) => item.isNew !== true),
  ]
}

export function SessionDiscardConfirmation({
  sessionName,
  worktrees,
  defaultExpandedChanges = false,
  defaultExpandedCommits = false,
  reviewAgain = false,
  mobile = false,
  onCancel,
  onDiscard,
}: SessionDiscardConfirmationProps) {
  const [expandedChanges, setExpandedChanges] = useState<ReadonlySet<string>>(
    () =>
      new Set(
        defaultExpandedChanges
          ? worktrees.map(({ sessionId }) => sessionId)
          : [],
      ),
  )
  const [expandedCommits, setExpandedCommits] = useState<ReadonlySet<string>>(
    () =>
      new Set(
        defaultExpandedCommits
          ? worktrees.map(({ sessionId }) => sessionId)
          : [],
      ),
  )
  const changesHeadingId = useId()
  const changesListId = useId()
  const commitsHeadingId = useId()
  const commitsListId = useId()
  const changes = worktrees.flatMap(({ changes }) => changes)
  const commits = worktrees.flatMap(({ commits }) => commits)
  const newFileCount = changes.filter(({ isNew }) => isNew === true).length
  const newCommitCount = commits.filter(({ isNew }) => isNew === true).length
  const title = reviewAgain
    ? 'Review the changes again'
    : 'Discard changes and close?'
  const newItems = formatNewItems(newFileCount, newCommitCount)
  const description = reviewAgain
    ? newItems.length > 0
      ? `Nothing was deleted: ${newItems} appeared after you confirmed. Discarding deletes these too.`
      : 'Nothing was deleted. Review the current changes before discarding them.'
    : `Deletes ${formatCount(worktrees.length, 'worktree', 'worktrees')} and closes this session with its selected descendants. Changes that are not saved elsewhere will be lost.`

  return (
    <ConfirmDialog
      className={`session-discard-confirmation${mobile ? ' session-discard-confirmation--mobile' : ''}`}
      title={title}
      description={
        <>
          <span className="session-discard-confirmation__meta">
            <span className="session-discard-confirmation__failed">
              Close failed
            </span>
            <strong title={sessionName}>{sessionName}</strong>
          </span>
          <span className="session-discard-confirmation__description">
            {description}
          </span>
        </>
      }
      confirmLabel="Discard and close"
      confirmVariant="danger"
      mobile={mobile}
      trapFocus={mobile}
      onCancel={onCancel}
      onConfirm={onDiscard}
    >
      <div className="session-discard-confirmation__items">
        {worktrees.map((worktree, index) => {
          const showAllChanges = expandedChanges.has(worktree.sessionId)
          const showAllCommits = expandedCommits.has(worktree.sessionId)
          const worktreeChangesHeadingId = `${changesHeadingId}-${String(index)}`
          const worktreeChangesListId = `${changesListId}-${String(index)}`
          const worktreeCommitsHeadingId = `${commitsHeadingId}-${String(index)}`
          const worktreeCommitsListId = `${commitsListId}-${String(index)}`
          return (
            <section
              className="session-discard-confirmation__worktree"
              key={worktree.sessionId}
            >
              <header>
                <strong title={worktree.sessionName}>
                  {worktree.sessionName}
                </strong>
                {worktree.branchName === null ? null : (
                  <code>{worktree.branchName}</code>
                )}
                <code className="session-discard-confirmation__worktree-path">
                  {worktree.worktreePath}
                </code>
              </header>
              {worktree.changes.length > 0 ? (
                <section aria-labelledby={worktreeChangesHeadingId}>
                  <div className="session-discard-confirmation__section-heading">
                    <h3 id={worktreeChangesHeadingId}>Uncommitted changes</h3>
                    <span>
                      {formatCount(worktree.changes.length, 'file', 'files')}
                    </span>
                  </div>
                  <ul id={worktreeChangesListId}>
                    {ordered(worktree.changes)
                      .slice(0, showAllChanges ? undefined : ITEMS_PER_SECTION)
                      .map(({ status, path, isNew = false }) => (
                        <li
                          className={
                            isNew
                              ? 'session-discard-confirmation__new-item'
                              : undefined
                          }
                          key={`${status}:${path}`}
                        >
                          <code
                            className={`session-discard-confirmation__status session-discard-confirmation__status--${status === '??' ? 'untracked' : status.toLowerCase()}`}
                          >
                            {status}
                          </code>
                          <code className="session-discard-confirmation__path">
                            {path}
                          </code>
                          {isNew ? (
                            <span className="session-discard-confirmation__new-badge">
                              New
                            </span>
                          ) : null}
                        </li>
                      ))}
                  </ul>
                  {worktree.changes.length > ITEMS_PER_SECTION &&
                  !showAllChanges ? (
                    <button
                      aria-controls={worktreeChangesListId}
                      aria-expanded={showAllChanges}
                      className="session-discard-confirmation__show-more"
                      onClick={() => {
                        setExpandedChanges((current) =>
                          new Set(current).add(worktree.sessionId),
                        )
                      }}
                      type="button"
                    >
                      {`Show ${String(worktree.changes.length - ITEMS_PER_SECTION)} more`}
                    </button>
                  ) : null}
                </section>
              ) : null}
              {worktree.commits.length > 0 ? (
                <section aria-labelledby={worktreeCommitsHeadingId}>
                  <div className="session-discard-confirmation__section-heading">
                    <h3 id={worktreeCommitsHeadingId}>Commits not on main</h3>
                    <span>
                      {formatCount(
                        worktree.commits.length,
                        'commit',
                        'commits',
                      )}
                    </span>
                  </div>
                  <ul id={worktreeCommitsListId}>
                    {ordered(worktree.commits)
                      .slice(0, showAllCommits ? undefined : ITEMS_PER_SECTION)
                      .map(({ sha, subject, isNew = false }) => (
                        <li
                          className={
                            isNew
                              ? 'session-discard-confirmation__new-item'
                              : undefined
                          }
                          key={sha}
                        >
                          <code>{sha.slice(0, 7)}</code>
                          <span className="session-discard-confirmation__subject">
                            {subject}
                          </span>
                          {isNew ? (
                            <span className="session-discard-confirmation__new-badge">
                              New
                            </span>
                          ) : null}
                        </li>
                      ))}
                  </ul>
                  {worktree.commits.length > ITEMS_PER_SECTION &&
                  !showAllCommits ? (
                    <button
                      aria-controls={worktreeCommitsListId}
                      aria-expanded={showAllCommits}
                      className="session-discard-confirmation__show-more"
                      onClick={() => {
                        setExpandedCommits((current) =>
                          new Set(current).add(worktree.sessionId),
                        )
                      }}
                      type="button"
                    >
                      {`Show ${String(worktree.commits.length - ITEMS_PER_SECTION)} more`}
                    </button>
                  ) : null}
                </section>
              ) : null}
            </section>
          )
        })}
      </div>
    </ConfirmDialog>
  )
}
