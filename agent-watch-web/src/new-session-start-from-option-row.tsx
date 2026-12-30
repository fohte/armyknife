import { Folder, GitBranch, GitPullRequest, Plus } from 'lucide-react'

import { formatLastUsed } from '#components/format-last-used'
import {
  type NewSessionStartFrom,
  type StartFromBranch,
} from '#new-session-start-from-model'
import {
  optionLabel,
  optionSubtitle,
  optionUpdatedAt,
  optionValue,
  type StartFromOption,
} from '#new-session-start-from-options'

export function startFromSelectionIcon(value: NewSessionStartFrom) {
  if (value.kind === 'new-worktree')
    return <Plus aria-hidden="true" size={15} />
  if (value.kind === 'no-worktree')
    return <Folder aria-hidden="true" size={15} />
  if (value.kind === 'branch')
    return (
      <GitBranch
        aria-hidden="true"
        className="new-session-start-from-branch-icon"
        size={15}
      />
    )
  return (
    <GitPullRequest
      aria-hidden="true"
      className={
        value.isDraft
          ? 'new-session-start-from-pr-icon is-draft'
          : 'new-session-start-from-pr-icon'
      }
      size={15}
    />
  )
}

export function StartFromOptionRow({
  option,
  selected,
  id,
  branchByName,
  now,
  onSelect,
  onActive,
}: {
  option: StartFromOption
  selected: boolean
  id: string
  branchByName: ReadonlyMap<string, StartFromBranch>
  now: Date
  onSelect: (option: StartFromOption) => void
  onActive: () => void
}) {
  const value = optionValue(option)
  const lastUsed = optionUpdatedAt(option)
  const sub = optionSubtitle(option, branchByName)

  return (
    <button
      id={id}
      aria-selected={selected}
      className="new-session-start-from-option"
      data-branch={option.kind === 'branch' ? 'true' : undefined}
      data-fixed={
        option.kind === 'new-worktree' || option.kind === 'no-worktree'
          ? 'true'
          : undefined
      }
      onClick={() => {
        onSelect(option)
      }}
      onMouseMove={onActive}
      role="option"
      tabIndex={-1}
      type="button"
    >
      {option.kind === 'pull-request' ? (
        <GitPullRequest
          aria-hidden="true"
          className={
            option.pullRequest.isDraft
              ? 'new-session-start-from-pr-icon is-draft'
              : 'new-session-start-from-pr-icon'
          }
          size={15}
        />
      ) : option.kind === 'branch' ? (
        <GitBranch
          aria-hidden="true"
          className="new-session-start-from-branch-icon"
          size={15}
        />
      ) : (
        startFromSelectionIcon(value)
      )}
      <span className="new-session-start-from-option-copy">
        <span className="new-session-start-from-option-title">
          {optionLabel(option)}
        </span>
        {sub.length === 0 ? null : (
          <span className="new-session-start-from-option-subtitle">{sub}</span>
        )}
      </span>
      {lastUsed === null ? null : (
        <span className="new-session-start-from-option-when">
          {formatLastUsed(lastUsed, now)}
        </span>
      )}
    </button>
  )
}
