import '#components/new-session-start-from.css'

import { Search } from 'lucide-react'
import { useEffect, useId, useRef } from 'react'
import { flushSync } from 'react-dom'

import { isImeKey } from '#components/compose-keys'
import { SessionStatus } from '#components/session-status'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import {
  matchesStartFromBranch,
  matchesStartFromPullRequest,
  type NewSessionStartFrom,
  pullRequestNumberFromUrl,
  type StartFromBranch,
  startFromBranchForSelection,
  type StartFromLoadStatus,
  type StartFromPullRequest,
  startFromPullRequestSubtitle,
  startFromSelectionTitle,
  startFromSessionCountText,
} from '#new-session-start-from-model'
import {
  StartFromOptionRow,
  startFromSelectionIcon,
} from '#new-session-start-from-option-row'
import {
  optionKey,
  optionValue,
  type StartFromOption,
} from '#new-session-start-from-options'
import type { Session } from '#types'

export type NewSessionStartFromProps = {
  value: NewSessionStartFrom
  branches: readonly StartFromBranch[]
  branchesStatus: StartFromLoadStatus
  pullRequests: readonly StartFromPullRequest[]
  pullRequestsStatus: StartFromLoadStatus
  sessions: readonly Session[]
  isOpen: boolean
  query: string
  activeKey: string | null
  isMobile?: boolean
  disabled?: boolean
  now?: Date
  onOpen: () => void
  onClose: () => void
  onQueryChange: (query: string) => void
  onActiveKeyChange: (key: string | null) => void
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
  activeKey,
  isMobile = false,
  disabled = false,
  now,
  onOpen,
  onClose,
  onQueryChange,
  onActiveKeyChange,
  onRetryPullRequests,
  onSelect,
  onOpenSession,
}: NewSessionStartFromProps) {
  const rootRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const searchInputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const isSelectingRef = useRef(false)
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
      : selectedBranch?.hasWorktree === true
        ? 'Reuses the existing worktree of this branch.'
        : null
  const noMatches =
    query.trim().length > 0 &&
    visiblePullRequests.length === 0 &&
    visibleBranches.length === 0 &&
    pullRequestsStatus !== 'loading' &&
    pullRequestsStatus !== 'failed' &&
    branchesStatus !== 'loading'
  const selectedOptionIndex = options.findIndex((option) => {
    const selectedOption = optionValue(option)
    if (value.kind === 'branch' && selectedOption.kind === 'pull-request')
      return selectedOption.branch === value.branch
    if (value.kind === 'pull-request' && selectedOption.kind === 'branch')
      return selectedOption.branch === value.branch
    if (selectedOption.kind !== value.kind) return false
    if (selectedOption.kind === 'pull-request' && value.kind === 'pull-request')
      return selectedOption.number === value.number
    if (selectedOption.kind === 'branch' && value.kind === 'branch')
      return selectedOption.branch === value.branch
    return true
  })
  const activeOptionIndex =
    activeKey === null
      ? -1
      : options.findIndex((option) => optionKey(option) === activeKey)
  const matchingPullRequestIndex =
    activeKey === null || activeOptionIndex !== -1
      ? -1
      : options.findIndex(
          (option) =>
            option.kind === 'pull-request' &&
            `branch-${option.pullRequest.branch}` === activeKey,
        )
  const resolvedActiveOptionIndex =
    activeOptionIndex === -1 ? matchingPullRequestIndex : activeOptionIndex
  const selectedIndex =
    resolvedActiveOptionIndex !== -1
      ? resolvedActiveOptionIndex
      : selectedOptionIndex !== -1
        ? selectedOptionIndex
        : query.trim().length === 0
          ? -1
          : 0
  const highlightedIndex =
    options.length === 0 || selectedIndex === -1
      ? -1
      : Math.min(selectedIndex, options.length - 1)
  const indexedOptions = options.map((option, index) => ({ option, index }))
  const fixedOptions = indexedOptions.filter(
    ({ option }) =>
      option.kind === 'new-worktree' || option.kind === 'no-worktree',
  )
  const pullRequestOptions = indexedOptions.filter(
    ({ option }) => option.kind === 'pull-request',
  )
  const branchOptions = indexedOptions.filter(
    ({ option }) => option.kind === 'branch',
  )

  useDismissableLayer(isOpen, onClose, [rootRef])
  useEffect(() => {
    listRef.current
      ?.querySelector<HTMLElement>('[aria-selected="true"]')
      ?.scrollIntoView({ block: 'nearest' })
  }, [highlightedIndex, isOpen])

  const selectOption = (option: StartFromOption) => {
    isSelectingRef.current = true
    flushSync(() => {
      onSelect(optionValue(option))
    })
    isSelectingRef.current = false
    onClose()
  }

  const closeList = () => {
    flushSync(onClose)
    buttonRef.current?.focus()
  }

  const renderOption = ({ option, index }: (typeof indexedOptions)[number]) => (
    <StartFromOptionRow
      branchByName={branchByName}
      id={`${id}-option-${String(index)}`}
      key={optionKey(option)}
      now={currentTime}
      onActive={() => {
        onActiveKeyChange(optionKey(option))
      }}
      onSelect={selectOption}
      option={option}
      selected={highlightedIndex === index}
    />
  )

  return (
    <div
      className="new-session-start-from"
      onBlur={(event) => {
        const next = event.relatedTarget
        if (
          !isSelectingRef.current &&
          isOpen &&
          next !== null &&
          !event.currentTarget.contains(next)
        )
          onClose()
      }}
      onKeyDown={(event) => {
        if (!isOpen || event.key !== 'Escape') return
        if (isImeKey(event)) {
          event.stopPropagation()
          return
        }
        event.preventDefault()
        event.stopPropagation()
        closeList()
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
              ref={searchInputRef}
              onChange={(event) => {
                onQueryChange(event.currentTarget.value)
                onActiveKeyChange(null)
              }}
              onKeyDown={(event) => {
                if (isImeKey(event)) return
                if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                  event.preventDefault()
                  if (options.length === 0) return
                  const nextIndex =
                    highlightedIndex === -1
                      ? event.key === 'ArrowDown'
                        ? 0
                        : options.length - 1
                      : Math.max(
                          0,
                          Math.min(
                            options.length - 1,
                            highlightedIndex +
                              (event.key === 'ArrowDown' ? 1 : -1),
                          ),
                        )
                  const option = options[nextIndex]
                  if (option !== undefined) onActiveKeyChange(optionKey(option))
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
            {startFromSelectionIcon(value)}
            <span className="new-session-start-from-current">
              <span className="new-session-start-from-current-title">
                {startFromSelectionTitle(value)}
                {startFromPullRequestSubtitle(value) === null ? null : (
                  <span className="new-session-start-from-current-subtitle">
                    {startFromPullRequestSubtitle(value)}
                  </span>
                )}
              </span>
            </span>
            <span className="new-session-start-from-change">Change</span>
          </button>
        )}
        {isOpen ? (
          <div
            aria-label="Start from"
            className="new-session-start-from-list"
            onClick={(event) => {
              if (
                !(event.target instanceof Element) ||
                event.target.closest('button') === null
              )
                closeList()
            }}
            onMouseDown={(event) => {
              if (
                event.target instanceof Element &&
                event.target.closest('button') !== null
              )
                event.preventDefault()
            }}
            id={listId}
            ref={listRef}
            role="listbox"
            tabIndex={-1}
          >
            {showFixedOptions ? (
              <div className="new-session-start-from-group">
                {fixedOptions.map(renderOption)}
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
                    {(['46%', '34%', '52%'] as const).map((width, index) => (
                      <div
                        className="new-session-start-from-skeleton"
                        key={index}
                      >
                        <span />
                        <span style={{ width }} />
                        <span />
                      </div>
                    ))}
                  </div>
                ) : pullRequestsStatus === 'failed' ? (
                  <div className="new-session-start-from-error">
                    <p role="alert">Could not load pull requests.</p>
                    <button
                      onClick={() => {
                        onRetryPullRequests()
                        searchInputRef.current?.focus()
                      }}
                      type="button"
                    >
                      Retry
                    </button>
                  </div>
                ) : (
                  pullRequestOptions.map(renderOption)
                )}
              </section>
            ) : null}
            {showBranches ? (
              <section className="new-session-start-from-group">
                <h2>BRANCHES</h2>
                {branchOptions.map(renderOption)}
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
      {!isOpen && note !== null ? (
        <p className="new-session-start-from-note">{note}</p>
      ) : null}
      {!isOpen && sharingSessions.length > 0 ? (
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
      ) : null}
    </div>
  )
}
