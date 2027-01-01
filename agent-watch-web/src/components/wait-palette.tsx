import '#components/wait-palette.css'
import '#components/wait-palette-mobile.css'

import { useEffect, useRef, useState } from 'react'

import { splitScopePrefix } from '#command-palette-model'
import { isImeKey } from '#components/compose-keys'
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
import { WaitPaletteHeader } from '#components/wait-palette-header'
import {
  handleTaskListKeyDown,
  handleWaitPaletteKeyDown,
} from '#components/wait-palette-keys'
import { WaitPaletteNoTask } from '#components/wait-palette-no-task'
import { WaitPaletteSummary } from '#components/wait-palette-summary'
import {
  WAIT_PALETTE_TASK_LIST_ID,
  waitPaletteTaskDomId,
  WaitPaletteTaskList,
} from '#components/wait-palette-task-list'
import {
  NO_TASK_SETUP,
  type WaitCandidate,
  type WaitPaletteError,
  type WaitPaletteTaskSetup,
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
  taskSetup?: WaitPaletteTaskSetup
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
  taskSetup = NO_TASK_SETUP,
  onQueryChange,
  onToggleCandidate,
  onRemoveCandidate,
  onConditionChange,
  onWait,
  onCancel,
}: WaitPaletteProps) {
  const dialogRef = useRef<HTMLElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const createRef = useRef<HTMLButtonElement>(null)
  const linkRef = useRef<HTMLButtonElement>(null)
  const [scope, setScope] = useState<WaitPaletteScope>('all')
  const [activeCandidateWasNavigated, setActiveCandidateWasNavigated] =
    useState(false)
  useFocusTrap({
    containerRef: dialogRef,
    initialFocusRef: searchRef,
    isActive: true,
  })

  const { pending, taskList } = taskSetup
  // While the task is being made, what to wait for can already be picked.
  const view =
    sessionTask !== null || pending !== null
      ? 'choose'
      : taskList !== null
        ? 'linkTask'
        : 'noTask'
  const failedFrom = taskSetup.failure?.from
  const previousView = useRef(view)
  // Declared after the focus trap, whose first focus this replaces.
  useEffect(() => {
    const leftList = previousView.current === 'linkTask'
    previousView.current = view
    // The button that was pressed takes the focus back.
    const target =
      view !== 'noTask'
        ? searchRef
        : leftList || failedFrom === 'link'
          ? linkRef
          : createRef
    target.current?.focus()
  }, [view, failedFrom])
  const [activeTaskIndex, setActiveTaskIndex] = useState(0)
  const tasks = taskList?.status === 'ready' ? taskList.tasks : []
  const shownTaskIndex =
    view !== 'linkTask' || isMobile
      ? null
      : Math.min(activeTaskIndex, Math.max(tasks.length - 1, 0))
  const activeTaskId =
    shownTaskIndex === null ? null : (tasks[shownTaskIndex]?.id ?? null)
  const selectedIds = selectedCandidates.map(({ id }) => id)
  const approvedIds = new Set(
    selectedCandidates
      .filter(({ condition }) => condition === 'approved')
      .map(({ id }) => id),
  )
  const searching = query.trim().length > 0
  // iPhone has no scope tabs, so a scope picked at a wider width must not stick.
  const activeScope =
    splitScopePrefix(query).scope === 'tasks'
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
  // Space toggles the active row, so until the arrows are used only the desktop
  // layout with an empty search has one. Elsewhere Space types into the search.
  const shownActiveCandidateId = activeCandidateWasNavigated
    ? (keyboardCandidates.find(({ id }) => id === activeCandidateId)?.id ??
      null)
    : searching || isMobile
      ? null
      : (keyboardCandidates.find(({ id }) => !selectedIds.includes(id))?.id ??
        null)
  // Candidate lists are rebuilt on every session update, so depending on them
  // would pull a scrolled list back to the active row.
  const activeRowId = activeTaskId ?? shownActiveCandidateId
  useEffect(() => {
    if (activeRowId === null) return
    const activeRow = dialogRef.current?.querySelector<HTMLElement>(
      '.wait-palette-row[data-active="true"]',
    )
    activeRow?.scrollIntoView({ block: 'nearest' })
  }, [activeRowId])
  const controlledListIds = visibleGroups
    .map(({ title }) => waitCandidateGroupDomId(title))
    .join(' ')
  const waitButtonDisabled =
    sessionTask === null || selectedCandidates.length === 0 || isSubmitting
  const waitButtonLabel = isSubmitting
    ? 'Saving…'
    : selectedCandidates.length === 0
      ? 'Wait'
      : `Wait for ${String(selectedCandidates.length)}`
  const selectScope = (value: WaitPaletteScope) => {
    setScope(value)
    setActiveCandidateWasNavigated(false)
    onActiveCandidateChange?.(null)
    const prefixed = splitScopePrefix(query)
    if (value !== 'tasks' && prefixed.scope === 'tasks') {
      onQueryChange?.(prefixed.rest)
    }
  }
  const openList = () => {
    setActiveTaskIndex(0)
    taskSetup.onOpenList()
  }
  return (
    <div
      className="wait-palette-overlay"
      data-mobile={isMobile || undefined}
      data-no-task={view === 'noTask' || undefined}
    >
      <section
        aria-label="Choose what to wait for"
        aria-modal="true"
        className="wait-palette"
        role="dialog"
        ref={dialogRef}
        tabIndex={-1}
        onKeyDown={(event) => {
          if (isImeKey(event)) {
            // The focus trap listens on the document and moves focus on Tab.
            event.stopPropagation()
            return
          }
          // A held Enter that opened ⌘K must not press the focused button.
          if (view !== 'choose' && event.key === 'Enter' && event.repeat) {
            event.preventDefault()
            return
          }
          if (view === 'linkTask') {
            handleTaskListKeyDown(event, {
              search: searchRef.current,
              tasks,
              activeIndex: shownTaskIndex,
              onBack: taskSetup.onCloseList,
              onNavigate: setActiveTaskIndex,
              onLink: taskSetup.onLink,
            })
            return
          }
          handleWaitPaletteKeyDown(event, {
            dialog: dialogRef.current,
            search: searchRef.current,
            isMobile,
            isSubmitting,
            canSave: sessionTask !== null,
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
        <WaitPaletteHeader
          view={view}
          isMobile={isMobile}
          isSubmitting={isSubmitting}
          sessionTitle={sessionTitle}
          sessionCategory={sessionCategory}
          query={view === 'linkTask' ? (taskList?.query ?? '') : query}
          searchRef={searchRef}
          activeDescendantId={
            activeTaskId !== null
              ? waitPaletteTaskDomId(activeTaskId)
              : view === 'choose' && shownActiveCandidateId !== null
                ? waitCandidateDomId(shownActiveCandidateId)
                : undefined
          }
          controlledListIds={
            view !== 'linkTask'
              ? controlledListIds
              : tasks.length > 0
                ? WAIT_PALETTE_TASK_LIST_ID
                : ''
          }
          onQueryChange={(nextQuery) => {
            if (view === 'linkTask') {
              setActiveTaskIndex(0)
              taskSetup.onListQueryChange(nextQuery)
              return
            }
            setActiveCandidateWasNavigated(false)
            onActiveCandidateChange?.(null)
            onQueryChange?.(nextQuery)
          }}
          onBack={taskSetup.onCloseList}
          onCancel={() => onCancel?.()}
          chips={
            view === 'choose' && selectedCandidates.length > 0 ? (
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
            ) : null
          }
          tabs={
            view !== 'choose' || isMobile ? null : (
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
            )
          }
        />
        <div className="wait-palette-content">
          {view === 'noTask' ? (
            <WaitPaletteNoTask
              sessionTitle={sessionTitle}
              repo={taskSetup.repo}
              failure={taskSetup.failure}
              unlinkedTaskNumber={taskSetup.unlinkedTaskNumber}
              createRef={createRef}
              linkRef={linkRef}
              onCreate={taskSetup.onCreate}
              onOpenList={openList}
            />
          ) : view === 'linkTask' && taskList !== null ? (
            <WaitPaletteTaskList
              list={taskList}
              now={new Date()}
              activeTaskId={activeTaskId}
              isMobile={isMobile}
              onLink={taskSetup.onLink}
              onCreate={taskSetup.onCreate}
              onRetry={() => {
                // The Retry button leaves with the failure.
                searchRef.current?.focus()
                taskSetup.onRetryList()
              }}
            />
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
                  isMobile={isMobile}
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
        {view === 'choose' && pending !== null && sessionTask === null ? (
          <p className="wait-palette-pending" role="status">
            {pending.type === 'create'
              ? 'Creating the tq task for this session…'
              : `Linking tq-${String(pending.taskNumber)} to this session…`}
          </p>
        ) : null}
        {view === 'choose' && selectedCandidates.length > 0 ? (
          <WaitPaletteSummary
            candidates={selectedCandidates}
            task={sessionTask}
            pendingTask={pending}
            linkedSessionCount={linkedSessionCount}
            onConditionChange={onConditionChange}
            onEscape={() => {
              searchRef.current?.focus()
            }}
          />
        ) : null}
        {view === 'linkTask' && !isMobile ? (
          <footer className="wait-palette-footer">
            <div className="wait-palette-hints">
              <span>
                <kbd>↑↓</kbd> Move
              </span>
              <span>
                <kbd>↵</kbd> Link
              </span>
              <span>
                <kbd>Esc</kbd> Back
              </span>
            </div>
          </footer>
        ) : null}
        {view !== 'choose' ? null : (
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
