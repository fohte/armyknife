import '#components/wait-palette.css'
import '#components/wait-palette-mobile.css'

import {
  Check,
  CircleDot,
  GitPullRequest,
  ListTodo,
  Search,
  Users,
  X,
} from 'lucide-react'
import { useRef } from 'react'

import { useFocusTrap } from '#components/use-focus-trap'

export type WaitCandidateKind = 'task' | 'pull-request' | 'issue' | 'session'
export type WaitPaletteScope =
  'all' | 'sessions' | 'tasks' | 'issues-and-pull-requests'

export type WaitCandidate = {
  id: string
  kind: WaitCandidateKind
  reference?: string
  title: string
  number?: number
  detail?: string
  status?: string
  disabled?: boolean
  waitsForTask?: string
}

type WaitPaletteProps = {
  sessionTitle: string
  sessionTask: WaitCandidate | null
  candidates: readonly WaitCandidate[]
  relatedCandidates?: readonly WaitCandidate[]
  recentCandidates?: readonly WaitCandidate[]
  selectedCandidates?: readonly WaitCandidate[]
  query?: string
  activeScope?: WaitPaletteScope
  activeCandidateId?: string | null
  selectionMode?: 'multiple' | 'single'
  isMobile?: boolean
  isWaiting?: boolean
  isLoading?: boolean
  isSubmitting?: boolean
  error?: string | null
  showTaskRecoveryActions?: boolean
  onQueryChange?: (query: string) => void
  onScopeChange?: (scope: WaitPaletteScope) => void
  onToggleCandidate?: (candidate: WaitCandidate) => void
  onRemoveCandidate?: (candidate: WaitCandidate) => void
  onWait?: () => void
  onCancel?: () => void
  onCreateTask?: () => void
  onLinkTask?: () => void
}

const scopes: readonly { id: WaitPaletteScope; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'sessions', label: 'Sessions' },
  { id: 'tasks', label: 'tq tasks #' },
  { id: 'issues-and-pull-requests', label: 'Issues and PRs' },
]

function kindLabel(candidate: WaitCandidate) {
  switch (candidate.kind) {
    case 'task':
      return candidate.number === undefined
        ? 'tq task'
        : `tq #${String(candidate.number)}`
    case 'pull-request':
      return candidate.number === undefined
        ? 'Pull request'
        : `PR #${String(candidate.number)}`
    case 'issue':
      return candidate.number === undefined
        ? 'Issue'
        : `Issue #${String(candidate.number)}`
    case 'session':
      return 'Session'
  }
}

function CandidateIcon({ kind }: { kind: WaitCandidateKind }) {
  switch (kind) {
    case 'task':
      return <ListTodo aria-hidden="true" />
    case 'pull-request':
      return <GitPullRequest aria-hidden="true" />
    case 'issue':
      return <CircleDot aria-hidden="true" />
    case 'session':
      return <Users aria-hidden="true" />
  }
}

function CandidateChip({
  candidate,
  onRemove,
}: {
  candidate: WaitCandidate
  onRemove?: ((candidate: WaitCandidate) => void) | undefined
}) {
  return (
    <span className="wait-palette-chip">
      <CandidateIcon kind={candidate.kind} />
      <span>{kindLabel(candidate)}</span>
      <span className="wait-palette-chip-title">{candidate.title}</span>
      {onRemove === undefined ? null : (
        <button
          aria-label={`Remove ${kindLabel(candidate)} ${candidate.title}`}
          className="wait-palette-chip-remove"
          type="button"
          onClick={() => {
            onRemove(candidate)
          }}
        >
          <X aria-hidden="true" />
        </button>
      )}
    </span>
  )
}

function CandidateRow({
  candidate,
  selected,
  active,
  onToggle,
}: {
  candidate: WaitCandidate
  selected: boolean
  active: boolean
  onToggle?: ((candidate: WaitCandidate) => void) | undefined
}) {
  return (
    <button
      aria-pressed={selected}
      className="wait-palette-row"
      data-active={active || undefined}
      data-selected={selected || undefined}
      disabled={candidate.disabled}
      type="button"
      onClick={() => onToggle?.(candidate)}
    >
      <span className="wait-palette-row-icon">
        <CandidateIcon kind={candidate.kind} />
      </span>
      <span className="wait-palette-row-copy">
        <span className="wait-palette-row-title">
          <span className="wait-palette-row-kind">{kindLabel(candidate)}</span>
          <strong>{candidate.title}</strong>
          {candidate.status === undefined ? null : (
            <span className="wait-palette-row-status">{candidate.status}</span>
          )}
        </span>
        {candidate.detail === undefined &&
        candidate.waitsForTask === undefined ? null : (
          <span className="wait-palette-row-detail">
            {candidate.detail}
            {candidate.waitsForTask === undefined ? null : (
              <span>waits for {candidate.waitsForTask}</span>
            )}
          </span>
        )}
      </span>
      {candidate.disabled === true ? (
        <span className="wait-palette-row-disabled">No tq task</span>
      ) : selected ? (
        <span className="wait-palette-row-check">
          <Check aria-hidden="true" />
        </span>
      ) : null}
    </button>
  )
}

function CandidateGroup({
  title,
  candidates,
  selectedIds,
  activeCandidateId,
  onToggleCandidate,
}: {
  title: string
  candidates: readonly WaitCandidate[]
  selectedIds: ReadonlySet<string>
  activeCandidateId: string | null
  onToggleCandidate?: ((candidate: WaitCandidate) => void) | undefined
}) {
  if (candidates.length === 0) return null

  return (
    <section className="wait-palette-group" aria-label={title}>
      <h3>{title}</h3>
      {candidates.map((candidate) => (
        <CandidateRow
          key={candidate.id}
          active={candidate.id === activeCandidateId}
          candidate={candidate}
          selected={selectedIds.has(candidate.id)}
          onToggle={onToggleCandidate}
        />
      ))}
    </section>
  )
}

export function WaitPalette({
  sessionTitle,
  sessionTask,
  candidates,
  relatedCandidates = [],
  recentCandidates = [],
  selectedCandidates = [],
  query = '',
  activeScope = 'all',
  activeCandidateId = null,
  selectionMode = 'multiple',
  isMobile = false,
  isWaiting = false,
  isLoading = false,
  isSubmitting = false,
  error = null,
  showTaskRecoveryActions = true,
  onQueryChange,
  onScopeChange,
  onToggleCandidate,
  onRemoveCandidate,
  onWait,
  onCancel,
  onCreateTask,
  onLinkTask,
}: WaitPaletteProps) {
  const dialogRef = useRef<HTMLElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  useFocusTrap({
    containerRef: dialogRef,
    initialFocusRef: searchRef,
    isActive: true,
  })
  const selectedIds = new Set(selectedCandidates.map(({ id }) => id))
  const noTask = sessionTask === null
  const actionLabel =
    selectionMode === 'single'
      ? 'Wait'
      : `Wait for ${String(selectedCandidates.length)}`
  const waitButtonDisabled =
    noTask || selectedCandidates.length === 0 || isSubmitting
  const waitButtonLabel = isSubmitting
    ? 'Saving…'
    : noTask
      ? 'Link a tq task to continue'
      : actionLabel
  const visibleCandidates = (items: readonly WaitCandidate[]) =>
    items.filter((candidate) => {
      switch (activeScope) {
        case 'all':
          return true
        case 'sessions':
          return candidate.kind === 'session'
        case 'tasks':
          return candidate.kind === 'task'
        case 'issues-and-pull-requests':
          return candidate.kind === 'issue' || candidate.kind === 'pull-request'
      }
    })

  return (
    <div
      className="wait-palette-overlay"
      data-mobile={isMobile || undefined}
      data-no-task={noTask || undefined}
    >
      <section
        aria-label="Choose what to wait for"
        aria-modal="true"
        className="wait-palette"
        role="dialog"
        ref={dialogRef}
        tabIndex={-1}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.preventDefault()
            if (!isSubmitting) onCancel?.()
            return
          }
          if (
            event.key === 'Enter' &&
            (event.metaKey || event.ctrlKey) &&
            !noTask &&
            !isSubmitting &&
            selectedCandidates.length > 0
          ) {
            event.preventDefault()
            onWait?.()
          }
        }}
      >
        <header className="wait-palette-header">
          <div className="wait-palette-heading">
            <span className="wait-palette-leading">›</span>
            <span>Later until done…</span>
            <span className="wait-palette-session-title">{sessionTitle}</span>
            {isMobile ? (
              <button
                className="wait-palette-cancel"
                disabled={isSubmitting}
                type="button"
                onClick={onCancel}
              >
                Cancel
              </button>
            ) : (
              <kbd className="wait-palette-escape">esc</kbd>
            )}
          </div>
          {selectedCandidates.length > 0 ? (
            <div aria-label="Waiting for" className="wait-palette-selected">
              {isWaiting ? (
                <span className="wait-palette-selected-label">WAITING FOR</span>
              ) : null}
              {selectedCandidates.map((candidate) => (
                <CandidateChip
                  key={candidate.id}
                  candidate={candidate}
                  onRemove={onRemoveCandidate}
                />
              ))}
              {isWaiting ? (
                <span className="wait-palette-add-another">
                  Add another to wait for
                </span>
              ) : null}
            </div>
          ) : null}
          <label className="wait-palette-search">
            <Search aria-hidden="true" />
            <input
              aria-label="Search sessions, tasks, issues, and pull requests"
              placeholder="Search sessions, tasks, issues, and PRs…"
              ref={searchRef}
              value={query}
              onChange={(event) => onQueryChange?.(event.currentTarget.value)}
            />
          </label>
          {isMobile ? null : (
            <nav aria-label="Filter candidates" className="wait-palette-scopes">
              {scopes.map((scope) => (
                <button
                  aria-current={activeScope === scope.id ? 'page' : undefined}
                  className={activeScope === scope.id ? 'is-active' : undefined}
                  key={scope.id}
                  type="button"
                  onClick={() => onScopeChange?.(scope.id)}
                >
                  {scope.label}
                </button>
              ))}
            </nav>
          )}
        </header>
        <div className="wait-palette-content">
          {noTask ? (
            <aside className="wait-palette-no-task">
              <div>
                <strong>No tq task linked</strong>
                <p>
                  Wait conditions are saved to a tq task, so link a task to make
                  this session wait.
                </p>
              </div>
              {showTaskRecoveryActions ? (
                <div className="wait-palette-no-task-actions">
                  <button
                    className="wait-palette-create"
                    type="button"
                    onClick={onCreateTask}
                  >
                    Create a tq task for it
                  </button>
                  <button
                    className="wait-palette-link"
                    type="button"
                    onClick={onLinkTask}
                  >
                    Link an existing task…
                  </button>
                </div>
              ) : null}
            </aside>
          ) : (
            <>
              {error === null ? null : (
                <p className="wait-palette-message" role="alert">
                  {error}
                </p>
              )}
              {isLoading ? (
                <p className="wait-palette-message" role="status">
                  Loading candidates…
                </p>
              ) : null}
              <CandidateGroup
                activeCandidateId={activeCandidateId}
                candidates={visibleCandidates(relatedCandidates)}
                onToggleCandidate={onToggleCandidate}
                selectedIds={selectedIds}
                title="RELATED TO THIS SESSION"
              />
              <CandidateGroup
                activeCandidateId={activeCandidateId}
                candidates={visibleCandidates(candidates)}
                onToggleCandidate={onToggleCandidate}
                selectedIds={selectedIds}
                title="MATCHING"
              />
              <CandidateGroup
                activeCandidateId={activeCandidateId}
                candidates={visibleCandidates(recentCandidates)}
                onToggleCandidate={onToggleCandidate}
                selectedIds={selectedIds}
                title="RECENT"
              />
            </>
          )}
        </div>
        <footer className="wait-palette-footer">
          {isMobile ? (
            <>
              {selectionMode === 'single' ? (
                <span className="wait-palette-single-hint">
                  Choose one item to bring this session back when it is done.
                </span>
              ) : null}
              <button
                className="wait-palette-wait"
                disabled={waitButtonDisabled}
                type="button"
                onClick={onWait}
              >
                {waitButtonLabel}
              </button>
            </>
          ) : (
            <>
              <div className="wait-palette-hints">
                <span>
                  <kbd>Space</kbd> Add
                </span>
                <span>
                  <kbd>⌫</kbd> Remove
                </span>
                <span>
                  <kbd>Tab</kbd> Scope
                </span>
              </div>
              <button
                className="wait-palette-wait"
                disabled={waitButtonDisabled}
                type="button"
                onClick={onWait}
              >
                {waitButtonLabel}
                <kbd>⌘ ↵</kbd>
              </button>
            </>
          )}
        </footer>
      </section>
    </div>
  )
}
