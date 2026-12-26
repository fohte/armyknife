import '#components/wait-palette.css'

import { ChevronLeft, Search } from 'lucide-react'
import { type ReactNode, type RefObject } from 'react'

type WaitPaletteHeaderProps = {
  // The list of tq tasks to link replaces the candidate search.
  view: 'choose' | 'noTask' | 'linkTask'
  isMobile: boolean
  isSubmitting: boolean
  sessionTitle: string
  sessionCategory: string
  query: string
  searchRef: RefObject<HTMLInputElement | null>
  activeDescendantId: string | undefined
  controlledListIds: string
  onQueryChange: (query: string) => void
  onBack: () => void
  onCancel: () => void
  // The chips of what has been picked.
  chips?: ReactNode
  tabs?: ReactNode
}

export function WaitPaletteHeader({
  view,
  isMobile,
  isSubmitting,
  sessionTitle,
  sessionCategory,
  query,
  searchRef,
  activeDescendantId,
  controlledListIds,
  onQueryChange,
  onBack,
  onCancel,
  chips,
  tabs,
}: WaitPaletteHeaderProps) {
  const noTask = view === 'noTask'
  const linking = view === 'linkTask'
  const searchField = (
    <label className="wait-palette-search">
      {isMobile && linking ? null : <Search aria-hidden="true" />}
      <input
        aria-autocomplete="list"
        aria-label={
          linking
            ? 'Search tq tasks'
            : 'Search sessions, tasks, issues, and pull requests'
        }
        aria-activedescendant={activeDescendantId}
        aria-controls={
          controlledListIds.length === 0 ? undefined : controlledListIds
        }
        aria-expanded={controlledListIds.length > 0}
        placeholder={
          linking
            ? 'Search tq tasks'
            : 'Search tq tasks, issues, PRs and sessions'
        }
        ref={searchRef}
        role="combobox"
        value={query}
        onChange={(event) => {
          onQueryChange(event.currentTarget.value)
        }}
      />
    </label>
  )
  const cancel = (
    <button
      className="wait-palette-cancel"
      disabled={isSubmitting}
      type="button"
      onClick={onCancel}
    >
      Cancel
    </button>
  )

  return (
    <header className="wait-palette-header">
      {isMobile && !noTask ? (
        <div className="wait-palette-mobile-search-row">
          {linking ? (
            <button
              aria-label="Back"
              className="wait-palette-back"
              type="button"
              onClick={onBack}
            >
              <ChevronLeft aria-hidden="true" />
            </button>
          ) : null}
          {searchField}
          {cancel}
        </div>
      ) : null}
      <div className="wait-palette-toolbar">
        <span className="wait-palette-entry-chip">
          <span aria-hidden="true">›</span>{' '}
          {linking ? 'Link a tq task…' : 'Later until done…'}
        </span>
        <span className="wait-palette-session-chip" title={sessionTitle}>
          <span
            aria-hidden="true"
            className="wait-palette-session-state"
            data-category={sessionCategory}
          />
          <span>{sessionTitle}</span>
        </span>
        {chips}
        {!isMobile && !noTask ? (
          <>
            {searchField}
            <kbd className="wait-palette-escape-hint">esc</kbd>
          </>
        ) : null}
        {isMobile && noTask ? cancel : null}
      </div>
      {tabs}
    </header>
  )
}
