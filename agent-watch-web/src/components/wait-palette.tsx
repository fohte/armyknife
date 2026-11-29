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
  onActiveCandidateChange?: (candidateId: string) => void
  isMobile?: boolean
  isLoading?: boolean
  isSubmitting?: boolean
  errors?: readonly string[]
  onQueryChange?: (query: string) => void
  onScopeChange?: (scope: WaitPaletteScope) => void
  onToggleCandidate?: (candidate: WaitCandidate) => void
  onRemoveCandidate?: (candidate: WaitCandidate) => void
  onWait?: () => void
  onCancel?: () => void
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
  onActiveCandidateChange,
  isMobile = false,
  isLoading = false,
  isSubmitting = false,
  errors = [],
  onQueryChange,
  onScopeChange,
  onToggleCandidate,
  onRemoveCandidate,
  onWait,
  onCancel,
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
  const waitButtonDisabled =
    noTask || selectedCandidates.length === 0 || isSubmitting
  const waitButtonLabel = isSubmitting
    ? 'Saving…'
    : noTask
      ? 'A tq task is required'
      : `Wait for ${String(selectedCandidates.length)}`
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
  const candidateGroups = [
    visibleCandidates(relatedCandidates),
    visibleCandidates(candidates),
    visibleCandidates(recentCandidates),
  ]
  const hasVisibleCandidates = candidateGroups.some((group) => group.length > 0)
  const keyboardCandidates = candidateGroups
    .flat()
    .filter((candidate) => candidate.disabled !== true)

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
            event.target === searchRef.current &&
            (event.key === 'ArrowDown' || event.key === 'ArrowUp') &&
            !isSubmitting &&
            keyboardCandidates.length > 0
          ) {
            event.preventDefault()
            const currentIndex = keyboardCandidates.findIndex(
              (candidate) => candidate.id === activeCandidateId,
            )
            const step = event.key === 'ArrowDown' ? 1 : -1
            const nextIndex =
              currentIndex === -1
                ? step === 1
                  ? 0
                  : keyboardCandidates.length - 1
                : (currentIndex + step + keyboardCandidates.length) %
                  keyboardCandidates.length
            const nextCandidate = keyboardCandidates[nextIndex]
            if (nextCandidate !== undefined) {
              onActiveCandidateChange?.(nextCandidate.id)
            }
            return
          }
          if (
            event.target === searchRef.current &&
            event.key === 'Enter' &&
            !event.metaKey &&
            !event.ctrlKey &&
            !noTask &&
            !isSubmitting
          ) {
            const activeCandidate = keyboardCandidates.find(
              (candidate) => candidate.id === activeCandidateId,
            )
            if (activeCandidate !== undefined) {
              event.preventDefault()
              onToggleCandidate?.(activeCandidate)
              return
            }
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
              {selectedCandidates.map((candidate) => (
                <CandidateChip
                  key={candidate.id}
                  candidate={candidate}
                  onRemove={onRemoveCandidate}
                />
              ))}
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
                <p>Wait conditions require a linked tq task.</p>
              </div>
            </aside>
          ) : (
            <>
              {errors.map((message) => (
                <p className="wait-palette-message" key={message} role="alert">
                  {message}
                </p>
              ))}
              {isLoading ? (
                <p className="wait-palette-message" role="status">
                  Loading candidates…
                </p>
              ) : null}
              {!isLoading && errors.length === 0 && !hasVisibleCandidates ? (
                <p className="wait-palette-message" role="status">
                  No candidates found.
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
            <button
              className="wait-palette-wait"
              disabled={waitButtonDisabled}
              type="button"
              onClick={onWait}
            >
              {waitButtonLabel}
            </button>
          ) : (
            <>
              <div className="wait-palette-hints">
                <span>
                  <kbd>↑</kbd> <kbd>↓</kbd> Navigate
                </span>
                <span>
                  <kbd>↵</kbd> Select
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
