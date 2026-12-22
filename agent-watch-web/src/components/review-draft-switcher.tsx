import '#components/review-draft-switcher.css'

import { ChevronDown, ChevronLeft, ChevronRight } from 'lucide-react'
import {
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'

import {
  isNewIssueDraft,
  kindLabel,
  type ReviewDocumentSummary,
  shortTargetLabel,
  targetLabel,
} from '#components/review-document-summary'
import { useDismissableLayer } from '#components/use-dismissable-layer'

type ReviewDraftSwitcherProps = {
  summaries: readonly ReviewDocumentSummary[]
  selectedId: string | null
  defaultOpen?: boolean
  onSelect: (id: string) => void
  children: ReactNode
}

// New issues of one repository all have the same short target label.
function draftName(summary: ReviewDocumentSummary) {
  const { title } = summary.target
  return isNewIssueDraft(summary) && title !== undefined && title !== ''
    ? title
    : shortTargetLabel(summary)
}

function accessibleName(summary: ReviewDocumentSummary) {
  return [
    `${kindLabel(summary)} ${targetLabel(summary)}`.trim(),
    summary.target.title,
  ]
    .filter(Boolean)
    .join(' · ')
}

function SwitchRow({
  summaries,
  selected,
  selectedIndex,
  defaultOpen,
  onSelect,
}: {
  summaries: readonly ReviewDocumentSummary[]
  selected: ReviewDocumentSummary
  selectedIndex: number
  defaultOpen: boolean
  onSelect: (id: string) => void
}) {
  const [open, setOpen] = useState(defaultOpen)
  const currentRef = useRef<HTMLButtonElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const position = `${String(selectedIndex + 1)} / ${String(summaries.length)}`

  useDismissableLayer(open, setOpen, [currentRef, listRef])

  useLayoutEffect(() => {
    if (!open) return
    listRef.current
      ?.querySelector<HTMLButtonElement>('[aria-selected="true"]')
      ?.focus()
  }, [open])

  const close = () => {
    currentRef.current?.focus()
    setOpen(false)
  }
  const selectByOffset = (offset: number) => {
    const next = summaries.at((selectedIndex + offset) % summaries.length)
    if (next !== undefined) onSelect(next.id)
  }
  const onListKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    // Tab keeps its default action, which then moves on from the row.
    if (event.key === 'Tab') {
      close()
      return
    }
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      close()
      return
    }
    const options = Array.from(
      event.currentTarget.querySelectorAll<HTMLButtonElement>(
        '[role="option"]',
      ),
    )
    const index = options.findIndex((option) => option === event.target)
    const destinations: Partial<Record<string, number>> = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      Home: 0,
      End: -1,
    }
    const destination = destinations[event.key]
    if (destination === undefined) return
    event.preventDefault()
    options.at(destination % options.length)?.focus()
  }

  return (
    <>
      <div className="review-draft-switcher-row">
        <button
          ref={currentRef}
          aria-expanded={open}
          aria-haspopup="listbox"
          aria-label={`${position} · ${accessibleName(selected)}`}
          className="review-draft-switcher-current"
          type="button"
          onClick={(event) => {
            // Safari does not focus a clicked button by itself.
            event.currentTarget.focus()
            setOpen(!open)
          }}
          onKeyDown={(event) => {
            if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
            event.preventDefault()
            setOpen(true)
          }}
        >
          <span className="review-draft-switcher-position">{position}</span>
          <strong className="review-draft-switcher-kind">
            {kindLabel(selected)}
          </strong>
          <span className="review-draft-switcher-name">
            {draftName(selected)}
          </span>
          <ChevronDown aria-hidden="true" size={14} />
        </button>
        <button
          aria-label="Previous draft"
          className="review-draft-switcher-step"
          type="button"
          onClick={() => {
            selectByOffset(-1)
          }}
        >
          <ChevronLeft aria-hidden="true" size={16} />
        </button>
        <button
          aria-label="Next draft"
          className="review-draft-switcher-step"
          type="button"
          onClick={() => {
            selectByOffset(1)
          }}
        >
          <ChevronRight aria-hidden="true" size={16} />
        </button>
      </div>
      {open ? (
        <div
          ref={listRef}
          aria-label="Drafts"
          className="review-draft-switcher-list"
          role="listbox"
          onMouseDown={(event) => {
            event.preventDefault()
          }}
          onKeyDown={onListKeyDown}
        >
          {summaries.map((item) => (
            <button
              key={item.id}
              aria-label={accessibleName(item)}
              aria-selected={item.id === selected.id}
              className="review-draft-switcher-option"
              role="option"
              type="button"
              onClick={() => {
                close()
                onSelect(item.id)
              }}
            >
              <span className="review-draft-switcher-option-kind">
                {kindLabel(item)}
              </span>
              <span className="review-draft-switcher-name">
                {draftName(item)}
              </span>
            </button>
          ))}
        </div>
      ) : null}
    </>
  )
}

// The selected draft is passed as children so that the row stays in place,
// with its focus, while that draft loads or fails to load.
export function ReviewDraftSwitcher({
  summaries,
  selectedId,
  defaultOpen = false,
  onSelect,
  children,
}: ReviewDraftSwitcherProps) {
  const selectedIndex = summaries.findIndex((item) => item.id === selectedId)
  const selected = summaries[selectedIndex]

  return (
    <div className="review-draft-switcher">
      {summaries.length > 1 && selected !== undefined ? (
        <SwitchRow
          summaries={summaries}
          selected={selected}
          selectedIndex={selectedIndex}
          defaultOpen={defaultOpen}
          onSelect={onSelect}
        />
      ) : null}
      {children}
    </div>
  )
}
