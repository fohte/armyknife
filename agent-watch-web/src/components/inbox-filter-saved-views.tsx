import '#components/inbox-filter-saved-views.css'

import { Button } from '@fohte/ui/button'
import { useEffect, useRef } from 'react'

import type { SavedInboxViewSummary } from '#saved-inbox-views'

type InboxFilterSavedViewsProps = {
  views: readonly SavedInboxViewSummary[]
  highlightedRow: number | null
  // The parent rebuilds `${idPrefix}${view.id}` for aria-activedescendant.
  idPrefix: string
  onSelect: (id: string) => void
  onDelete: (id: string) => void
}

export function InboxFilterSavedViews({
  views,
  highlightedRow,
  idPrefix,
  onSelect,
  onDelete,
}: InboxFilterSavedViewsProps) {
  const listRef = useRef<HTMLUListElement>(null)
  useEffect(() => {
    if (highlightedRow === null) return
    listRef.current?.children[highlightedRow]?.scrollIntoView({
      block: 'nearest',
    })
  }, [highlightedRow])

  return (
    <ul
      ref={listRef}
      aria-label="Views"
      className="inbox-filter-options inbox-filter-views"
    >
      {views.map((view, row) => (
        <li
          key={view.id}
          className={`inbox-filter-view${row === highlightedRow ? ' is-highlighted' : ''}`}
        >
          <Button
            id={`${idPrefix}${view.id}`}
            type="button"
            variant="plain"
            className="inbox-filter-view-select"
            onClick={() => {
              onSelect(view.id)
            }}
          >
            <span className="inbox-filter-view-name">{view.name}</span>
            <span
              className={`inbox-filter-view-count${view.countTone === null ? '' : ` is-${view.countTone}`}`}
            >
              {view.count}
            </span>
          </Button>
          <Button
            type="button"
            variant="plain"
            aria-label={`Delete ${view.name} view`}
            className="inbox-filter-view-delete"
            onClick={() => {
              onDelete(view.id)
            }}
          >
            ×
          </Button>
        </li>
      ))}
    </ul>
  )
}
