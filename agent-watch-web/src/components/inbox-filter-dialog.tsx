import '#components/inbox-filter-mobile.css'

import { Button } from '@fohte/ui/button'
import { type KeyboardEvent, useEffect, useId, useRef, useState } from 'react'

import { InboxFilterSavedViews } from '#components/inbox-filter-saved-views'
import { MobileSheet } from '#components/mobile-sheet'
import {
  filterInboxItems,
  formatInboxFilterQuery,
  getInboxFilterKeyAt,
  getInboxFilterOptions,
  INBOX_FILTER_FIELDS,
  type InboxFilterKey,
  normalizeInboxFilterValue,
  parseInboxFilterQuery,
} from '#inbox-filter'
import { listInboxItems } from '#inbox-items'
import type { SavedInboxViewSummary } from '#saved-inbox-views'
import type { Session } from '#types'

const NO_SAVED_VIEWS: readonly SavedInboxViewSummary[] = []

type InboxFilterDialogProps = {
  sessions: readonly Session[]
  query: string
  initialSelectedKey?: InboxFilterKey | undefined
  savedViews?: readonly SavedInboxViewSummary[]
  onSelectSavedView?: (id: string) => void
  onDeleteSavedView?: ((id: string) => boolean) | undefined
  onQueryChange: (query: string) => void
  onApply: () => void
  onClose: () => void
  mobile?: boolean
}

export function InboxFilterDialog({
  sessions,
  query,
  initialSelectedKey,
  savedViews = NO_SAVED_VIEWS,
  onSelectSavedView = () => undefined,
  onDeleteSavedView = () => true,
  onQueryChange,
  onApply,
  onClose,
  mobile = false,
}: InboxFilterDialogProps) {
  const [selectedKey, setSelectedKey] = useState<InboxFilterKey | 'views'>(
    initialSelectedKey ?? 'views',
  )
  const [highlightedIndex, setHighlightedIndex] = useState(() =>
    !mobile && query === '' ? 0 : null,
  )
  const inputRef = useRef<HTMLInputElement>(null)
  const viewIdPrefix = useId()
  const hasSavedViews = savedViews.length > 0
  const activeKey =
    selectedKey === 'views' && !hasSavedViews ? 'project' : selectedKey
  // Undefined while Views is selected.
  const selectedField = INBOX_FILTER_FIELDS.find(
    (field) => field.key === activeKey,
  )
  // The row that Enter picks.
  const highlightedRow =
    selectedField !== undefined || highlightedIndex === null
      ? null
      : Math.min(highlightedIndex, savedViews.length - 1)
  const highlightedView =
    highlightedRow === null ? undefined : savedViews[highlightedRow]
  const draftFilters = parseInboxFilterQuery(query)
  const matchingItemCount = filterInboxItems(
    listInboxItems(sessions),
    draftFilters,
  ).length
  const selectedValues =
    draftFilters.find((filter) => filter.key === activeKey)?.values ?? []
  const options =
    selectedField === undefined
      ? []
      : getInboxFilterOptions(sessions, draftFilters, selectedField.key)
  useEffect(() => {
    if (!mobile) inputRef.current?.focus()
  }, [mobile])

  function toggleValue(key: InboxFilterKey, value: string) {
    setHighlightedIndex(null)
    const filters = parseInboxFilterQuery(query)
    const current = filters.find((filter) => filter.key === key)
    const nextValues = (current?.values ?? []).filter(
      (currentValue) =>
        normalizeInboxFilterValue(key, currentValue) !==
        normalizeInboxFilterValue(key, value),
    )
    if (nextValues.length === (current?.values.length ?? 0)) {
      nextValues.push(value)
    }
    const nextFilters = filters.filter((filter) => filter.key !== key)
    if (nextValues.length > 0) {
      nextFilters.push({ key, values: nextValues })
    }
    onQueryChange(formatInboxFilterQuery(nextFilters))
  }

  function handleInputKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (
      event.nativeEvent.isComposing ||
      Reflect.get(event.nativeEvent, 'keyCode') === 229
    ) {
      // Keeps the Enter that confirms an IME conversion from submitting.
      if (event.key === 'Enter') event.preventDefault()
      return
    }
    if (mobile || selectedField !== undefined) return
    if (event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
    event.preventDefault()
    const step = event.key === 'ArrowDown' ? 1 : -1
    const last = savedViews.length - 1
    setHighlightedIndex(
      highlightedRow === null
        ? step === 1
          ? 0
          : last
        : Math.max(0, Math.min(last, highlightedRow + step)),
    )
  }

  function deleteSavedView(id: string) {
    const index = savedViews.findIndex((view) => view.id === id)
    // Keeps the highlight on the same view when a row above it goes away.
    if (
      onDeleteSavedView(id) &&
      highlightedRow !== null &&
      index < highlightedRow
    ) {
      setHighlightedIndex(highlightedRow - 1)
    }
    // The clicked button can disappear, which would drop focus out of the dialog.
    if (!mobile) inputRef.current?.focus()
  }

  const content = (
    <>
      <form
        className="inbox-filter-search-row"
        onSubmit={(event) => {
          event.preventDefault()
          if (highlightedView === undefined) onApply()
          else onSelectSavedView(highlightedView.id)
        }}
      >
        <input
          ref={inputRef}
          aria-activedescendant={
            highlightedView === undefined
              ? undefined
              : `${viewIdPrefix}${highlightedView.id}`
          }
          aria-label="Inbox filter query"
          className="inbox-filter-query"
          onChange={(event) => {
            const { value, selectionStart } = event.currentTarget
            onQueryChange(value)
            setHighlightedIndex(null)
            const key = getInboxFilterKeyAt(
              value,
              selectionStart ?? value.length,
            )
            if (key !== undefined) setSelectedKey(key)
          }}
          onKeyDown={handleInputKeyDown}
          placeholder="Filter by project, kind…"
          value={query}
        />
        <span className="inbox-filter-key-help">
          <kbd>↵</kbd> apply · <kbd>esc</kbd> close
        </span>
        {mobile ? (
          <Button
            type="button"
            variant="plain"
            className="inbox-filter-cancel"
            onClick={onClose}
          >
            Cancel
          </Button>
        ) : null}
      </form>
      <div className="inbox-filter-picker">
        <nav aria-label="Filter fields" className="inbox-filter-fields">
          {hasSavedViews ? (
            <Button
              type="button"
              variant="plain"
              aria-current={activeKey === 'views' ? 'true' : undefined}
              className={`inbox-filter-field${activeKey === 'views' ? ' is-selected' : ''}`}
              onClick={() => {
                setSelectedKey('views')
                if (!mobile) inputRef.current?.focus()
              }}
            >
              <span>Views</span>
            </Button>
          ) : null}
          {INBOX_FILTER_FIELDS.map((field) => (
            <Button
              key={field.key}
              type="button"
              variant="plain"
              aria-current={activeKey === field.key ? 'true' : undefined}
              className={`inbox-filter-field${activeKey === field.key ? ' is-selected' : ''}`}
              onClick={() => {
                setSelectedKey(field.key)
              }}
            >
              <span>{field.label}</span>
              <code>{field.prefix}</code>
            </Button>
          ))}
        </nav>
        {selectedField === undefined ? (
          <InboxFilterSavedViews
            views={savedViews}
            highlightedRow={highlightedRow}
            idPrefix={viewIdPrefix}
            onSelect={onSelectSavedView}
            onDelete={deleteSavedView}
          />
        ) : (
          <div
            aria-label={`${selectedField.label} values`}
            className="inbox-filter-options"
            role="group"
          >
            {options.length > 0 ? (
              options.map((option) => {
                const checked = selectedValues.some(
                  (value) =>
                    normalizeInboxFilterValue(selectedField.key, value) ===
                    normalizeInboxFilterValue(selectedField.key, option.value),
                )
                return (
                  <label key={option.value} className="inbox-filter-option">
                    <input
                      checked={checked}
                      onChange={() => {
                        toggleValue(selectedField.key, option.value)
                      }}
                      type="checkbox"
                    />
                    <span
                      className="inbox-filter-option-label"
                      data-tone={
                        selectedField.key === 'kind'
                          ? option.value.toLowerCase()
                          : undefined
                      }
                    >
                      {selectedField.key === 'task'
                        ? `tq-${option.value}`
                        : option.value}
                    </span>
                    <span className="inbox-filter-option-count">
                      {option.count}
                    </span>
                  </label>
                )
              })
            ) : (
              <p className="inbox-filter-no-values">No values available</p>
            )}
          </div>
        )}
      </div>
      <p className="inbox-filter-example">
        Type to filter:{' '}
        <code>project:web-app kind:review,question task:#123</code>
      </p>
      {mobile ? (
        <div className="inbox-filter-mobile-footer">
          <p>
            Type to filter:{' '}
            <code>project:sample-service kind:review task:#123</code>
          </p>
          <Button type="button" variant="plain" onClick={onApply}>
            Show {matchingItemCount}{' '}
            {matchingItemCount === 1 ? 'item' : 'items'}
          </Button>
        </div>
      ) : null}
    </>
  )

  if (mobile) {
    return (
      <MobileSheet
        className="inbox-filter-mobile-dialog"
        initialFocusRef={inputRef}
        label="Filter inbox"
        onClose={onClose}
        presentation="fullscreen"
      >
        {content}
      </MobileSheet>
    )
  }

  return (
    <div
      className="inbox-filter-overlay"
      onClick={onClose}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault()
          onClose()
        }
      }}
    >
      <section
        aria-label="Filter inbox"
        aria-modal="true"
        className="inbox-filter-dialog"
        role="dialog"
        onClick={(event) => {
          event.stopPropagation()
        }}
      >
        {content}
      </section>
    </div>
  )
}
