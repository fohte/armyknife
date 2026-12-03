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
  joinedWaitConditions,
  savedBlockersSentence,
} from '#components/wait-palette-summary'
import type {
  WaitCandidate,
  WaitPaletteError,
} from '#components/wait-palette-types'

export type {
  WaitCandidate,
  WaitPaletteError,
} from '#components/wait-palette-types'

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
  onWait,
  onCancel,
}: WaitPaletteProps) {
  const dialogRef = useRef<HTMLElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const [scope, setScope] = useState<
    'all' | 'sessions' | 'tasks' | 'issues-and-prs'
  >('all')
  const [activeCandidateWasNavigated, setActiveCandidateWasNavigated] =
    useState(false)
  useEffect(() => {
    if (activeCandidateId === null) return
    const activeRow = dialogRef.current?.querySelector<HTMLElement>(
      '.wait-palette-row[data-active="true"]',
    )
    activeRow?.scrollIntoView({ block: 'nearest' })
  }, [
    activeCandidateId,
    candidates,
    query,
    recentCandidates,
    relatedCandidates,
  ])
  useFocusTrap({
    containerRef: dialogRef,
    initialFocusRef: searchRef,
    isActive: true,
  })

  const noTask = sessionTask === null
  const selectedIds = selectedCandidates.map(({ id }) => id)
  const searching = query.trim().length > 0
  const activeScope = query.trim().startsWith('#') ? 'tasks' : scope
  const matchesScope = (candidate: WaitCandidate) => {
    if (activeScope === 'all') return true
    if (activeScope === 'sessions') return candidate.kind === 'session'
    if (activeScope === 'tasks') return candidate.kind === 'task'
    return candidate.kind === 'issue' || candidate.kind === 'pull-request'
  }
  const groupedCandidates: {
    title: string
    candidates: readonly WaitCandidate[]
  }[] = searching
    ? [
        {
          title: 'TQ TASKS',
          candidates: candidates.filter(
            (candidate) => candidate.kind === 'task' && matchesScope(candidate),
          ),
        },
        {
          title: 'ISSUES AND PRS',
          candidates: candidates.filter(
            (candidate) =>
              (candidate.kind === 'issue' ||
                candidate.kind === 'pull-request') &&
              matchesScope(candidate),
          ),
        },
        {
          title: 'SESSIONS',
          candidates: candidates.filter(
            (candidate) =>
              candidate.kind === 'session' && matchesScope(candidate),
          ),
        },
      ]
    : [
        {
          title: 'RELATED TO THIS SESSION',
          candidates: relatedCandidates.filter(matchesScope),
        },
        {
          title: 'RECENT',
          candidates: recentCandidates.filter(matchesScope),
        },
      ]
  const visibleGroups = groupedCandidates.filter(
    ({ candidates: groupCandidates }) => groupCandidates.length > 0,
  )
  const keyboardCandidates = visibleGroups
    .flatMap(({ candidates: groupCandidates }) => groupCandidates)
    .filter((candidate) => candidate.disabled !== true)
  const visibleActiveCandidateId = keyboardCandidates.some(
    ({ id }) => id === activeCandidateId,
  )
    ? activeCandidateId
    : null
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
          if (event.nativeEvent.isComposing) return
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
              setActiveCandidateWasNavigated(true)
            }
            return
          }
          if (
            event.key === ' ' &&
            event.target === searchRef.current &&
            !noTask &&
            !isSubmitting &&
            activeCandidateId !== null &&
            (!searching || activeCandidateWasNavigated)
          ) {
            const activeCandidate = keyboardCandidates.find(
              (candidate) => candidate.id === activeCandidateId,
            )
            if (activeCandidate !== undefined) {
              event.preventDefault()
              onToggleCandidate?.(activeCandidate)
            }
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
          {isMobile && !noTask ? (
            <div className="wait-palette-mobile-search-row">
              <SearchField
                activeCandidateId={visibleActiveCandidateId}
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
                onRemove={onRemoveCandidate}
              />
            ) : null}
            {!isMobile && !noTask ? (
              <>
                <SearchField
                  activeCandidateId={visibleActiveCandidateId}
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
          {noTask ? null : (
            <div aria-label="Filter candidates" className="wait-palette-tabs">
              {(
                [
                  ['all', 'All'],
                  ['sessions', 'Sessions'],
                  ['tasks', 'tq tasks #'],
                  ['issues-and-prs', 'Issues and PRs'],
                ] as const
              ).map(([value, label]) => (
                <button
                  aria-pressed={activeScope === value}
                  className="wait-palette-tab"
                  key={value}
                  type="button"
                  onMouseDown={(event) => {
                    event.preventDefault()
                  }}
                  onClick={() => {
                    setScope(value)
                    setActiveCandidateWasNavigated(false)
                    onActiveCandidateChange?.(null)
                    if (
                      value !== 'tasks' &&
                      query.trimStart().startsWith('#')
                    ) {
                      onQueryChange?.(query.replace(/^\s*#\s*/, ''))
                    }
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
                What it waits for is saved as blockers on its tq task, so every
                session of that task waits with it. Create or link a task first.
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
                  activeCandidateId={activeCandidateId}
                  candidates={group.candidates}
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
          <div aria-label="Wait summary" className="wait-palette-summary">
            <p>Waits until {joinedWaitConditions(selectedCandidates)}</p>
            <p>{savedBlockersSentence(sessionTask, linkedSessionCount)}</p>
          </div>
        ) : null}
        {noTask ? null : (
          <footer className="wait-palette-footer">
            <div className="wait-palette-hints">
              <span>
                <kbd>Space</kbd> Add
              </span>
            </div>
            <div className="wait-palette-actions">
              <span>
                <kbd className="wait-palette-filter-hint"># tq task</kbd>
              </span>
              <button
                className="wait-palette-wait"
                disabled={waitButtonDisabled}
                type="button"
                onClick={onWait}
              >
                {waitButtonLabel}
                {!isMobile && selectedCandidates.length > 0 ? (
                  <kbd>⌘ ↵</kbd>
                ) : null}
              </button>
            </div>
          </footer>
        )}
      </section>
    </div>
  )
}
