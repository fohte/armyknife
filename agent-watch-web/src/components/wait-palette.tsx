import '#components/wait-palette.css'
import '#components/wait-palette-mobile.css'

import { Search } from 'lucide-react'
import { type RefObject, useEffect, useRef, useState } from 'react'

import { useFocusTrap } from '#components/use-focus-trap'
import {
  waitCandidateDomId,
  waitCandidateGroupDomId,
  WaitPaletteCandidateGroup,
  WaitPaletteSelectedChips,
} from '#components/wait-palette-candidates'
import {
  visibleCandidateGroups,
  WAIT_PALETTE_SCOPES,
  type WaitPaletteScope,
} from '#components/wait-palette-groups'
import { handleWaitPaletteKeyDown } from '#components/wait-palette-keys'
import { WaitPaletteSummary } from '#components/wait-palette-summary'
import type {
  WaitCandidate,
  WaitPaletteError,
} from '#components/wait-palette-types'
import type { PullRequestCondition } from '#types'

export type { WaitPaletteError } from '#components/wait-palette-types'

type WaitPaletteProps = {
  sessionTitle: string
  sessionCategory?: string
  sessionTask: WaitCandidate | null
  linkedSessionCount: number
  candidates: readonly WaitCandidate[]
  relatedCandidates?: readonly WaitCandidate[]
  recentCandidates?: readonly WaitCandidate[]
  selectedCandidates?: readonly WaitCandidate[]
  query?: string
  activeCandidateId?: string | null
  onActiveCandidateChange?: (candidateId: string | null) => void
  isMobile?: boolean
  isLoading?: boolean
  isSubmitting?: boolean
  errors?: readonly WaitPaletteError[]
  onQueryChange?: (query: string) => void
  onToggleCandidate?: (candidate: WaitCandidate) => void
  onRemoveCandidate?: (candidate: WaitCandidate) => void
  onConditionChange?: (
    candidate: WaitCandidate,
    condition: PullRequestCondition,
  ) => void
  onWait?: () => void
  onCancel?: () => void
}

function SessionChip({ title, category }: { title: string; category: string }) {
  return (
    <span className="wait-palette-session-chip" title={title}>
      <span
        aria-hidden="true"
        className="wait-palette-session-state"
        data-category={category}
      />
      <span>{title}</span>
    </span>
  )
}

function SearchField({
  query,
  searchRef,
  activeCandidateId,
  controlledListIds,
  onQueryChange,
  onSearchChanged,
}: {
  query: string
  searchRef: RefObject<HTMLInputElement | null>
  activeCandidateId: string | null
  controlledListIds: string
  onQueryChange?: ((query: string) => void) | undefined
  onSearchChanged?: (() => void) | undefined
}) {
  return (
    <label className="wait-palette-search">
      <Search aria-hidden="true" />
      <input
        aria-autocomplete="list"
        aria-label="Search sessions, tasks, issues, and pull requests"
        aria-activedescendant={
          activeCandidateId === null
            ? undefined
            : waitCandidateDomId(activeCandidateId)
        }
        aria-controls={
          controlledListIds.length === 0 ? undefined : controlledListIds
        }
        aria-expanded={controlledListIds.length > 0}
        placeholder="Search tq tasks, issues, PRs and sessions"
        ref={searchRef}
        role="combobox"
        value={query}
        onChange={(event) => {
          onSearchChanged?.()
          onQueryChange?.(event.currentTarget.value)
        }}
      />
    </label>
  )
}

export function WaitPalette({
  sessionTitle,
  sessionCategory = 'needs_action',
  sessionTask,
  linkedSessionCount,
  candidates,
  relatedCandidates = [],
  recentCandidates = [],
  selectedCandidates = [],
  query = '',
  activeCandidateId = null,
  onActiveCandidateChange,
  isMobile = false,
  isLoading = false,
  isSubmitting = false,
  errors = [],
  onQueryChange,
  onToggleCandidate,
  onRemoveCandidate,
  onConditionChange,
  onWait,
  onCancel,
}: WaitPaletteProps) {
  const dialogRef = useRef<HTMLElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const [scope, setScope] = useState<WaitPaletteScope>('all')
  const [activeCandidateWasNavigated, setActiveCandidateWasNavigated] =
    useState(false)
  useFocusTrap({
    containerRef: dialogRef,
    initialFocusRef: searchRef,
    isActive: true,
  })

  const noTask = sessionTask === null
  const selectedIds = selectedCandidates.map(({ id }) => id)
  const approvedIds = new Set(
    selectedCandidates
      .filter(({ condition }) => condition === 'approved')
      .map(({ id }) => id),
  )
  const searching = query.trim().length > 0
  // iPhone has no scope tabs, so a scope picked at a wider width must not stick.
  const activeScope = query.trim().startsWith('#')
    ? 'tasks'
    : isMobile
      ? 'all'
      : scope
  const visibleGroups = visibleCandidateGroups({
    searching,
    scope: activeScope,
    candidates,
    relatedCandidates,
    recentCandidates,
  })
  const keyboardCandidates = visibleGroups
    .flatMap(({ candidates: groupCandidates }) => groupCandidates)
    .filter((candidate) => candidate.disabled !== true)
  // With an empty search, Space has to work before any arrow key is pressed. A
  // click alone makes no row active, or Space would be taken from the search.
  // The mobile layout, which also covers narrow desktop windows, has a row only
  // once the arrows are used.
  const shownActiveCandidateId = activeCandidateWasNavigated
    ? (keyboardCandidates.find(({ id }) => id === activeCandidateId)?.id ??
      null)
    : searching || isMobile
      ? null
      : (keyboardCandidates.find(({ id }) => !selectedIds.includes(id))?.id ??
        null)
  // Candidate lists are rebuilt on every session update, so depending on them
  // would pull a scrolled list back to the active row.
  useEffect(() => {
    if (shownActiveCandidateId === null) return
    const activeRow = dialogRef.current?.querySelector<HTMLElement>(
      '.wait-palette-row[data-active="true"]',
    )
    activeRow?.scrollIntoView({ block: 'nearest' })
  }, [shownActiveCandidateId])
  const controlledListIds = visibleGroups
    .map(({ title }) => waitCandidateGroupDomId(title))
    .join(' ')
  const waitButtonDisabled =
    noTask || selectedCandidates.length === 0 || isSubmitting
  const waitButtonLabel = isSubmitting
    ? 'Saving…'
    : selectedCandidates.length === 0
      ? 'Wait'
      : `Wait for ${String(selectedCandidates.length)}`
  const selectScope = (value: WaitPaletteScope) => {
    setScope(value)
    setActiveCandidateWasNavigated(false)
    onActiveCandidateChange?.(null)
    if (value !== 'tasks' && query.trimStart().startsWith('#')) {
      onQueryChange?.(query.replace(/^\s*#\s*/, ''))
    }
  }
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
          handleWaitPaletteKeyDown(event, {
            dialog: dialogRef.current,
            search: searchRef.current,
            isMobile,
            isSubmitting,
            noTask,
            query,
            activeScope,
            activeCandidateId: shownActiveCandidateId,
            keyboardCandidates,
            selectedCandidates,
            onCancel,
            onSelectScope: selectScope,
            onNavigate: (candidateId) => {
              onActiveCandidateChange?.(candidateId)
              setActiveCandidateWasNavigated(true)
            },
            onToggleCandidate,
            onRemoveCandidate,
            onWait,
          })
        }}
      >
        <header className="wait-palette-header">
          {isMobile && !noTask ? (
            <div className="wait-palette-mobile-search-row">
              <SearchField
                activeCandidateId={shownActiveCandidateId}
                controlledListIds={controlledListIds}
                onQueryChange={onQueryChange}
                onSearchChanged={() => {
                  setActiveCandidateWasNavigated(false)
                  onActiveCandidateChange?.(null)
                }}
                query={query}
                searchRef={searchRef}
              />
              <button
                className="wait-palette-cancel"
                disabled={isSubmitting}
                type="button"
                onClick={() => onCancel?.()}
              >
                Cancel
              </button>
            </div>
          ) : null}
          <div className="wait-palette-toolbar">
            <span className="wait-palette-entry-chip">
              <span aria-hidden="true">›</span> Later until done…
            </span>
            <SessionChip category={sessionCategory} title={sessionTitle} />
            {selectedCandidates.length > 0 ? (
              <WaitPaletteSelectedChips
                candidates={selectedCandidates}
                onRemove={
                  onRemoveCandidate &&
                  ((candidate) => {
                    onRemoveCandidate(candidate)
                    // The hinted keys only work from the search field. Not on
                    // iPhone, where focusing it opens the keyboard.
                    if (!isMobile) searchRef.current?.focus()
                  })
                }
              />
            ) : null}
            {!isMobile && !noTask ? (
              <>
                <SearchField
                  activeCandidateId={shownActiveCandidateId}
                  controlledListIds={controlledListIds}
                  onQueryChange={onQueryChange}
                  onSearchChanged={() => {
                    setActiveCandidateWasNavigated(false)
                    onActiveCandidateChange?.(null)
                  }}
                  query={query}
                  searchRef={searchRef}
                />
                <kbd className="wait-palette-escape-hint">esc</kbd>
              </>
            ) : null}
            {isMobile && noTask ? (
              <button
                className="wait-palette-cancel"
                disabled={isSubmitting}
                type="button"
                onClick={() => onCancel?.()}
              >
                Cancel
              </button>
            ) : null}
          </div>
          {noTask || isMobile ? null : (
            <div aria-label="Filter candidates" className="wait-palette-tabs">
              {WAIT_PALETTE_SCOPES.map(([value, label]) => (
                <button
                  aria-pressed={activeScope === value}
                  className="wait-palette-tab"
                  key={value}
                  type="button"
                  onMouseDown={(event) => {
                    event.preventDefault()
                  }}
                  onClick={() => {
                    selectScope(value)
                  }}
                >
                  {label}
                </button>
              ))}
            </div>
          )}
        </header>
        <div className="wait-palette-content">
          {noTask ? (
            <aside className="wait-palette-no-task">
              <h2>This session has no tq task</h2>
              <p>
                What it waits for is saved on its tq task, so every session of
                that task waits with it. Create or link a task first.
              </p>
            </aside>
          ) : (
            <>
              {errors.map((error) => (
                <p
                  className="wait-palette-message"
                  data-error-type={error.type}
                  key={error.type}
                  role="alert"
                >
                  {error.message}
                </p>
              ))}
              {isLoading ? (
                <p className="wait-palette-message" role="status">
                  Loading candidates…
                </p>
              ) : null}
              {!isLoading && visibleGroups.length === 0 ? (
                <p className="wait-palette-message" role="status">
                  No candidates found.
                </p>
              ) : null}
              {visibleGroups.map((group) => (
                <WaitPaletteCandidateGroup
                  key={group.title}
                  activeCandidateId={shownActiveCandidateId}
                  candidates={group.candidates.map((candidate) =>
                    approvedIds.has(candidate.id)
                      ? { ...candidate, condition: 'approved' as const }
                      : candidate,
                  )}
                  onToggleCandidate={onToggleCandidate}
                  onActiveCandidateChange={(candidateId) => {
                    onActiveCandidateChange?.(candidateId)
                  }}
                  selectedIds={selectedIds}
                  title={group.title}
                />
              ))}
            </>
          )}
        </div>
        {!noTask && selectedCandidates.length > 0 ? (
          <WaitPaletteSummary
            candidates={selectedCandidates}
            task={sessionTask}
            linkedSessionCount={linkedSessionCount}
            onConditionChange={onConditionChange}
            onEscape={() => {
              searchRef.current?.focus()
            }}
          />
        ) : null}
        {noTask ? null : (
          <footer className="wait-palette-footer">
            {isMobile ? null : (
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
            )}
            <div className="wait-palette-actions">
              {isMobile ? null : (
                <span>
                  <kbd className="wait-palette-filter-hint"># tq task</kbd>
                </span>
              )}
              <button
                className="wait-palette-wait"
                disabled={waitButtonDisabled}
                type="button"
                onClick={onWait}
              >
                {waitButtonLabel}
                {isMobile ? null : <kbd>⌘↵</kbd>}
              </button>
            </div>
          </footer>
        )}
      </section>
    </div>
  )
}
