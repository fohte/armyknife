import '#components/wait-palette.css'
import '#components/wait-palette-mobile.css'

import { Search } from 'lucide-react'
import { type RefObject, useEffect, useRef } from 'react'

import { useFocusTrap } from '#components/use-focus-trap'
import {
  WaitPaletteCandidateGroup,
  WaitPaletteSelectedChips,
} from '#components/wait-palette-candidates'
import type {
  WaitCandidate,
  WaitPaletteError,
} from '#components/wait-palette-types'

export type {
  WaitCandidate,
  WaitCandidateKind,
  WaitPaletteError,
} from '#components/wait-palette-types'

type WaitPaletteProps = {
  sessionTitle: string
  sessionCategory?: string
  sessionTask: WaitCandidate | null
  linkedSessionCount?: number
  candidates: readonly WaitCandidate[]
  relatedCandidates?: readonly WaitCandidate[]
  recentCandidates?: readonly WaitCandidate[]
  selectedCandidates?: readonly WaitCandidate[]
  query?: string
  activeCandidateId?: string | null
  onActiveCandidateChange?: (candidateId: string) => void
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

function selectedCondition(candidate: WaitCandidate) {
  switch (candidate.kind) {
    case 'task':
      return candidate.number === undefined
        ? `${candidate.title} is closed`
        : `tq #${String(candidate.number)} is closed`
    case 'pull-request':
      return candidate.number === undefined
        ? `${candidate.title} is merged`
        : `PR #${String(candidate.number)} is merged`
    case 'issue':
      return candidate.number === undefined
        ? `${candidate.title} is closed`
        : `issue #${String(candidate.number)} is closed`
    case 'session':
      return `session “${candidate.title}” is done`
  }
}

function joinedConditions(candidates: readonly WaitCandidate[]) {
  const values = candidates.map(selectedCondition)
  if (values.length < 2) return values[0] ?? ''
  return `${values.slice(0, -1).join(', ')} and ${values.at(-1) ?? ''}`
}

function sessionCountSentence(count: number, taskNumber: number) {
  if (count === 1) {
    return `Saved on tq #${String(taskNumber)}, so its session goes to Later.`
  }
  const countDescription =
    count === 2
      ? 'both of its sessions'
      : `all ${String(count)} of its sessions`
  return `Saved on tq #${String(taskNumber)}, so ${countDescription} go to Later.`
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
  onQueryChange,
}: {
  query: string
  searchRef: RefObject<HTMLInputElement | null>
  onQueryChange?: ((query: string) => void) | undefined
}) {
  return (
    <label className="wait-palette-search">
      <Search aria-hidden="true" />
      <input
        aria-label="Search sessions, tasks, issues, and pull requests"
        placeholder="Search tq tasks, issues, PRs and sessions"
        ref={searchRef}
        value={query}
        onChange={(event) => onQueryChange?.(event.currentTarget.value)}
      />
    </label>
  )
}

export function WaitPalette({
  sessionTitle,
  sessionCategory = 'needs_action',
  sessionTask,
  linkedSessionCount = 1,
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
  const groupedCandidates: {
    title: string
    candidates: readonly WaitCandidate[]
  }[] = searching
    ? [
        {
          title: 'TQ TASKS',
          candidates: candidates.filter(({ kind }) => kind === 'task'),
        },
        {
          title: 'ISSUES AND PRS',
          candidates: candidates.filter(
            ({ kind }) => kind === 'issue' || kind === 'pull-request',
          ),
        },
        {
          title: 'SESSIONS',
          candidates: candidates.filter(({ kind }) => kind === 'session'),
        },
      ]
    : [
        { title: 'RELATED TO THIS SESSION', candidates: relatedCandidates },
        { title: 'RECENT', candidates: recentCandidates },
      ]
  const visibleGroups = groupedCandidates.filter(
    ({ candidates: groupCandidates }) => groupCandidates.length > 0,
  )
  const keyboardCandidates = visibleGroups
    .flatMap(({ candidates: groupCandidates }) => groupCandidates)
    .filter((candidate) => candidate.disabled !== true)
  const waitButtonDisabled =
    noTask || selectedCandidates.length === 0 || isSubmitting
  const waitButtonLabel = isSubmitting
    ? 'Saving…'
    : selectedCandidates.length === 0
      ? 'Wait'
      : `Wait for ${String(selectedCandidates.length)}`
  const sessionCountSentenceText =
    sessionTask === null
      ? ''
      : sessionCountSentence(linkedSessionCount, sessionTask.number ?? 0)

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
              const nextRow = Array.from(
                dialogRef.current?.querySelectorAll<HTMLButtonElement>(
                  '.wait-palette-row',
                ) ?? [],
              ).find((row) => row.dataset.candidateId === nextCandidate.id)
              if (nextRow === undefined) {
                onActiveCandidateChange?.(nextCandidate.id)
              } else {
                nextRow.focus()
              }
            }
            return
          }
          if (
            event.key === ' ' &&
            event.target !== searchRef.current &&
            !noTask &&
            !isSubmitting &&
            activeCandidateId !== null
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
            !event.metaKey &&
            !event.ctrlKey &&
            event.target instanceof HTMLElement &&
            event.target.matches('.wait-palette-row')
          ) {
            event.preventDefault()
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
                onQueryChange={onQueryChange}
                query={query}
                searchRef={searchRef}
              />
              <button
                className="wait-palette-cancel"
                disabled={isSubmitting}
                type="button"
                onClick={onCancel}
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
              <SearchField
                onQueryChange={onQueryChange}
                query={query}
                searchRef={searchRef}
              />
            ) : null}
            {!isMobile && !noTask ? (
              <kbd className="wait-palette-escape">esc</kbd>
            ) : null}
            {isMobile && noTask ? (
              <button
                className="wait-palette-cancel"
                disabled={isSubmitting}
                type="button"
                onClick={onCancel}
              >
                Cancel
              </button>
            ) : null}
          </div>
        </header>
        <div className="wait-palette-content">
          {noTask ? (
            <aside className="wait-palette-no-task">
              <h2>This session has no tq task</h2>
              <p>
                What it waits for is saved on its tq task, so every session of
                that task waits with it. Link a tq task to this session first.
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
                  onActiveCandidateChange={onActiveCandidateChange}
                  onToggleCandidate={onToggleCandidate}
                  selectedIds={selectedIds}
                  title={group.title}
                />
              ))}
            </>
          )}
        </div>
        {!noTask && selectedCandidates.length > 0 ? (
          <div aria-label="Wait summary" className="wait-palette-summary">
            <p>Waits until {joinedConditions(selectedCandidates)}</p>
            <p>{sessionCountSentenceText}</p>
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
