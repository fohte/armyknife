import '#components/new-session-start-from.css'

import { Folder, GitBranch, GitPullRequest, Plus, Search } from 'lucide-react'
import { useEffect, useId, useRef } from 'react'
import { flushSync } from 'react-dom'

import { formatLastUsed } from '#components/format-last-used'
import { SessionStatus } from '#components/session-status'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import {
  matchesStartFromBranch,
  matchesStartFromPullRequest,
  type NewSessionStartFrom,
  pullRequestNumberFromUrl,
  type StartFromBranch,
  startFromBranchForSelection,
  startFromBranchSummary,
  type StartFromPullRequest,
  startFromPullRequestSubtitle,
  startFromSelectionTitle,
  startFromSessionCountText,
} from '#new-session-start-from-model'
import {
  optionKey,
  optionLabel,
  optionSubtitle,
  optionUpdatedAt,
  optionValue,
  type StartFromOption,
} from '#new-session-start-from-options'
import type { Session } from '#types'

type LoadStatus = 'idle' | 'loading' | 'loaded' | 'failed'

function selectionIcon(value: NewSessionStartFrom) {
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

function StartFromOptionRow({
  option,
  selected,
  id,
  isMobile,
  branchByName,
  now,
  onSelect,
  onActive,
}: {
  option: StartFromOption
  selected: boolean
  id: string
  isMobile: boolean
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
      data-mobile={isMobile ? 'true' : undefined}
      onClick={() => {
        onSelect(option)
      }}
      onMouseDown={(event) => {
        event.preventDefault()
      }}
      onMouseMove={onActive}
      role="option"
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
        selectionIcon(value)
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

export type NewSessionStartFromProps = {
  value: NewSessionStartFrom
  branches: readonly StartFromBranch[]
  branchesStatus: LoadStatus
  pullRequests: readonly StartFromPullRequest[]
  pullRequestsStatus: LoadStatus
  sessions: readonly Session[]
  isOpen: boolean
  query: string
  activeIndex: number | null
  isMobile?: boolean
  disabled?: boolean
  now?: Date
  onOpen: () => void
  onClose: () => void
  onQueryChange: (query: string) => void
  onActiveIndexChange: (index: number) => void
  onRetryPullRequests: () => void
  onSelect: (selection: NewSessionStartFrom) => void
  onOpenSession: (id: string) => void
}

export function NewSessionStartFrom({
  value,
  branches,
  branchesStatus,
  pullRequests,
  pullRequestsStatus,
  sessions,
  isOpen,
  query,
  activeIndex,
  isMobile = false,
  disabled = false,
  now,
  onOpen,
  onClose,
  onQueryChange,
  onActiveIndexChange,
  onRetryPullRequests,
  onSelect,
  onOpenSession,
}: NewSessionStartFromProps) {
  const rootRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const id = useId()
  const listId = `${id}-list`
  const currentTime = now ?? new Date()
  const urlNumber = pullRequestNumberFromUrl(query)
  const pullRequestBranches = new Set(pullRequests.map(({ branch }) => branch))
  const branchByName = new Map(branches.map((branch) => [branch.name, branch]))
  const visiblePullRequests = pullRequests.filter((pullRequest) =>
    matchesStartFromPullRequest(query, pullRequest),
  )
  const visibleBranches =
    urlNumber === null
      ? branches.filter(
          (branch) =>
            !pullRequestBranches.has(branch.name) &&
            matchesStartFromBranch(query, branch),
        )
      : []
  const showFixedOptions = query.trim().length === 0
  const showPullRequests =
    pullRequestsStatus === 'loading' ||
    pullRequestsStatus === 'failed' ||
    visiblePullRequests.length > 0
  const showBranches = branchesStatus === 'loaded' && visibleBranches.length > 0
  const options: StartFromOption[] = [
    ...(showFixedOptions
      ? ([
          { kind: 'new-worktree' },
          { kind: 'no-worktree' },
        ] satisfies StartFromOption[])
      : []),
    ...visiblePullRequests.map((pullRequest): StartFromOption => ({
      kind: 'pull-request',
      pullRequest,
    })),
    ...visibleBranches.map((branch): StartFromOption => ({
      kind: 'branch',
      branch,
    })),
  ]
  const selectedBranch = startFromBranchForSelection(value, branches)
  const selectedSummary = startFromBranchSummary(selectedBranch)
  const sharingSessions =
    selectedBranch === undefined
      ? []
      : selectedBranch.sessionIds.flatMap((sessionId) => {
          const session = sessions.find(
            ({ id: candidateId }) => candidateId === sessionId,
          )
          return session === undefined ? [] : [session]
        })
  const note =
    selectedBranch !== undefined && selectedBranch.sessionIds.length > 0
      ? `${startFromSessionCountText(selectedBranch.sessionIds.length)} already ${selectedBranch.sessionIds.length === 1 ? 'uses' : 'use'} this worktree. The new session shares its files.`
      : selectedBranch?.hasWorktree === true && selectedSummary !== null
        ? 'Reuses the existing worktree of this branch.'
        : null
  const noMatches =
    query.trim().length > 0 &&
    visiblePullRequests.length === 0 &&
    visibleBranches.length === 0 &&
    pullRequestsStatus !== 'loading' &&
    pullRequestsStatus !== 'failed' &&
    branchesStatus === 'loaded'
  const selectedOptionIndex = options.findIndex((option) => {
    const selectedOption = optionValue(option)
    if (selectedOption.kind !== value.kind) return false
    if (selectedOption.kind === 'pull-request' && value.kind === 'pull-request')
      return selectedOption.number === value.number
    if (selectedOption.kind === 'branch' && value.kind === 'branch')
      return selectedOption.branch === value.branch
    return true
  })
  const selectedIndex =
    activeIndex ?? (selectedOptionIndex === -1 ? 0 : selectedOptionIndex)
  const highlightedIndex =
    options.length === 0 ? 0 : Math.min(selectedIndex, options.length - 1)

  useDismissableLayer(isOpen, onClose, [rootRef])
  useEffect(() => {
    listRef.current
      ?.querySelector<HTMLElement>('[aria-selected="true"]')
      ?.scrollIntoView({ block: 'nearest' })
  }, [highlightedIndex, isOpen])

  const selectOption = (option: StartFromOption) => {
    flushSync(() => {
      onSelect(optionValue(option))
    })
    if (isOpen) onClose()
  }

  return (
    <div
      className="new-session-start-from"
      onBlur={(event) => {
        const next = event.relatedTarget
        if (isOpen && next !== null && !event.currentTarget.contains(next))
          onClose()
      }}
      onKeyDown={(event) => {
        if (!isOpen || event.key !== 'Escape') return
        event.preventDefault()
        event.stopPropagation()
        flushSync(onClose)
        buttonRef.current?.focus()
      }}
      ref={rootRef}
    >
      <span className="new-session-start-from-label">Start from</span>
      <div className="new-session-start-from-control">
        {isOpen ? (
          <div className="new-session-start-from-field is-open">
            <Search aria-hidden="true" size={15} />
            <input
              aria-activedescendant={
                options[highlightedIndex] === undefined
                  ? undefined
                  : `${id}-option-${String(highlightedIndex)}`
              }
              aria-controls={listId}
              aria-expanded="true"
              aria-label="Start from"
              aria-haspopup="listbox"
              autoComplete="off"
              autoFocus
              disabled={disabled}
              onChange={(event) => {
                onQueryChange(event.currentTarget.value)
                onActiveIndexChange(0)
              }}
              onKeyDown={(event) => {
                if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                  event.preventDefault()
                  if (options.length === 0) return
                  const next =
                    highlightedIndex + (event.key === 'ArrowDown' ? 1 : -1)
                  onActiveIndexChange(
                    Math.max(0, Math.min(options.length - 1, next)),
                  )
                  return
                }
                if (event.key !== 'Enter') return
                event.preventDefault()
                if (event.shiftKey || event.altKey) return
                const option = options[highlightedIndex]
                if (option !== undefined) selectOption(option)
              }}
              placeholder={
                isMobile
                  ? 'Search or paste a PR URL'
                  : 'Search pull requests and branches, or paste a PR URL'
              }
              role="combobox"
              value={query}
            />
          </div>
        ) : (
          <button
            aria-label="Change what to start from"
            aria-controls={listId}
            aria-expanded="false"
            aria-haspopup="listbox"
            className={`new-session-start-from-field${value.kind === 'branch' ? ' is-branch' : ''}`}
            disabled={disabled}
            onClick={onOpen}
            ref={buttonRef}
            role="combobox"
            type="button"
          >
            {selectionIcon(value)}
            <span className="new-session-start-from-current">
              <span className="new-session-start-from-current-title">
                {startFromSelectionTitle(value)}
              </span>
              {startFromPullRequestSubtitle(value) === null ? null : (
                <span className="new-session-start-from-current-subtitle">
                  {startFromPullRequestSubtitle(value)}
                </span>
              )}
            </span>
            <span className="new-session-start-from-change">Change</span>
          </button>
        )}
        {isOpen ? (
          <div
            aria-label="Start from"
            className={`new-session-start-from-list${isMobile ? ' is-mobile' : ''}`}
            id={listId}
            ref={listRef}
            role="listbox"
          >
            {showFixedOptions ? (
              <div className="new-session-start-from-group">
                {options.slice(0, 2).map((option, index) => (
                  <StartFromOptionRow
                    branchByName={branchByName}
                    id={`${id}-option-${String(index)}`}
                    isMobile={isMobile}
                    key={optionKey(option)}
                    now={currentTime}
                    onActive={() => {
                      onActiveIndexChange(index)
                    }}
                    onSelect={selectOption}
                    option={option}
                    selected={highlightedIndex === index}
                  />
                ))}
              </div>
            ) : null}
            {showPullRequests ? (
              <section className="new-session-start-from-group">
                <h2>PULL REQUESTS</h2>
                {pullRequestsStatus === 'loading' ? (
                  <div
                    aria-label="Loading pull requests"
                    className="new-session-start-from-loading"
                    role="status"
                  >
                    {[0, 1, 2].map((index) => (
                      <div
                        className="new-session-start-from-skeleton"
                        key={index}
                      >
                        <span />
                        <span />
                        <span />
                      </div>
                    ))}
                  </div>
                ) : pullRequestsStatus === 'failed' ? (
                  <div className="new-session-start-from-error">
                    <p role="alert">Could not load pull requests.</p>
                    <button onClick={onRetryPullRequests} type="button">
                      Retry
                    </button>
                  </div>
                ) : (
                  visiblePullRequests.map((pullRequest, index) => (
                    <StartFromOptionRow
                      branchByName={branchByName}
                      id={`${id}-option-${String((showFixedOptions ? 2 : 0) + index)}`}
                      isMobile={isMobile}
                      key={`pr-${String(pullRequest.number)}`}
                      now={currentTime}
                      onActive={() => {
                        onActiveIndexChange((showFixedOptions ? 2 : 0) + index)
                      }}
                      onSelect={selectOption}
                      option={{ kind: 'pull-request', pullRequest }}
                      selected={
                        highlightedIndex === (showFixedOptions ? 2 : 0) + index
                      }
                    />
                  ))
                )}
              </section>
            ) : null}
            {showBranches ? (
              <section className="new-session-start-from-group">
                <h2>BRANCHES</h2>
                {visibleBranches.map((branch, index) => {
                  const optionIndex =
                    (showFixedOptions ? 2 : 0) +
                    visiblePullRequests.length +
                    index
                  return (
                    <StartFromOptionRow
                      branchByName={branchByName}
                      id={`${id}-option-${String(optionIndex)}`}
                      isMobile={isMobile}
                      key={`branch-${branch.name}`}
                      now={currentTime}
                      onActive={() => {
                        onActiveIndexChange(optionIndex)
                      }}
                      onSelect={selectOption}
                      option={{ kind: 'branch', branch }}
                      selected={highlightedIndex === optionIndex}
                    />
                  )
                })}
              </section>
            ) : null}
            {noMatches ? (
              <p className="new-session-start-from-empty" role="status">
                No open pull requests or branches match.
              </p>
            ) : null}
          </div>
        ) : null}
      </div>
      {note === null ? null : (
        <p className="new-session-start-from-note">{note}</p>
      )}
      {sharingSessions.length === 0 ? null : (
        <div className="new-session-start-from-sharers">
          {sharingSessions.map((session) => (
            <button
              aria-label={`Open session ${session.title}`}
              className="new-session-start-from-sharer"
              key={session.id}
              onClick={() => {
                onOpenSession(session.id)
              }}
              type="button"
            >
              <SessionStatus session={session} />
              <span>{session.title}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
