import '#components/review-document-labels.css'

import {
  type KeyboardEvent,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'

import {
  parseSearchTerms,
  type SearchDocument,
  searchGroups,
  searchHits,
} from '#palette-search'

type ReviewDocumentLabelsProps = {
  labels: readonly string[]
  suggestions: readonly string[]
  disabled: boolean
  initialInputValue?: string
  onChange: (labels: string[]) => void
}

function describeLabel(label: string): SearchDocument {
  return {
    title: label,
    fields: [[8, label]],
    numbers: [],
    tiesKeepOrder: true,
  }
}

function getMatchingLabels(
  suggestions: readonly string[],
  labels: readonly string[],
  query: string,
) {
  // The trailing space stops `parseSearchTerms` from dropping letters typed
  // after kana as unfinished romaji, so `グループb` does not suggest `グループa`.
  const terms = parseSearchTerms(`${query} `)
  // `searchGroups` returns every row without terms, as for `-`.
  if (terms.length === 0) return []
  const selectedLabels = new Set(labels.map((label) => label.toLowerCase()))
  const available = suggestions.filter(
    (label) => !selectedLabels.has(label.toLowerCase()),
  )
  const [matches = []] = searchGroups([available], terms, describeLabel)
  // The search drops symbols, which would read `C#` as `c`.
  const symbolWords = terms
    .map(({ raw }) => raw.toLowerCase())
    .filter((word) => /^[^\p{L}\p{N}]|[^\p{L}\p{N}]$/u.test(word))
  // Enter adds a suggestion in place of the input, so `size/S` must not
  // suggest `size/M`.
  return matches.filter((label) => {
    const folded = label.normalize('NFKC').toLowerCase()
    return (
      symbolWords.every((word) => folded.includes(word)) &&
      searchHits(terms, describeLabel(label)).every((hit) => !hit.typos)
    )
  })
}

export function ReviewDocumentLabels({
  labels,
  suggestions,
  disabled,
  initialInputValue = '',
  onChange,
}: ReviewDocumentLabelsProps) {
  const [inputValue, setInputValue] = useState(initialInputValue)
  const [activeIndex, setActiveIndex] = useState(0)
  const [dismissedQuery, setDismissedQuery] = useState<string | null>(null)
  const suggestionsRef = useRef<HTMLUListElement>(null)
  const suggestionsId = useId()
  const query = inputValue.trim()
  const matchingLabels = getMatchingLabels(suggestions, labels, query)
  const isOpen = matchingLabels.length > 0 && dismissedQuery !== query
  const selectedIndex = Math.min(
    activeIndex,
    Math.max(matchingLabels.length - 1, 0),
  )
  const activeOptionId = isOpen
    ? `${suggestionsId}-option-${String(selectedIndex)}`
    : undefined

  useLayoutEffect(() => {
    if (!isOpen) return
    suggestionsRef.current
      ?.querySelector<HTMLButtonElement>('[aria-selected="true"]')
      ?.scrollIntoView({ block: 'nearest' })
  }, [isOpen, selectedIndex])

  const addLabel = (value: string) => {
    const nextLabel = value.trim()
    if (nextLabel.length > 0) onChange([...labels, nextLabel])
    setInputValue('')
    setActiveIndex(0)
    setDismissedQuery(null)
  }

  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (
      event.nativeEvent.isComposing ||
      Reflect.get(event.nativeEvent, 'keyCode') === 229
    ) {
      return
    }
    if (isOpen && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
      event.preventDefault()
      const direction = event.key === 'ArrowDown' ? 1 : -1
      setActiveIndex(
        (index) =>
          (index + direction + matchingLabels.length) % matchingLabels.length,
      )
      return
    }
    if (event.key === 'Escape' && isOpen) {
      event.preventDefault()
      event.stopPropagation()
      setDismissedQuery(query)
      return
    }
    if (event.key !== 'Enter') return
    event.preventDefault()
    addLabel(
      isOpen ? (matchingLabels[selectedIndex] ?? inputValue) : inputValue,
    )
  }

  return (
    <div className="review-document-label-field">
      <div className="review-document-issue-chips">
        {labels.map((label, index) => (
          <span
            key={`${label}-${String(index)}`}
            className="review-document-issue-chip"
          >
            {label}
            <button
              aria-label={`Remove label ${label}`}
              disabled={disabled}
              type="button"
              onClick={() => {
                onChange(labels.filter((_, labelIndex) => labelIndex !== index))
              }}
            >
              ×
            </button>
          </span>
        ))}
        <input
          aria-activedescendant={activeOptionId}
          aria-autocomplete="list"
          aria-controls={suggestionsId}
          aria-expanded={isOpen}
          aria-haspopup="listbox"
          aria-label="Add label"
          className="review-document-issue-add-field review-document-issue-add-field--label"
          disabled={disabled}
          placeholder="Add label"
          role="combobox"
          value={inputValue}
          onBlur={() => {
            addLabel(inputValue)
          }}
          onChange={(event) => {
            setInputValue(event.currentTarget.value)
            setActiveIndex(0)
            setDismissedQuery(null)
          }}
          onKeyDown={handleKeyDown}
        />
      </div>
      {isOpen ? (
        <ul
          aria-label="Label suggestions"
          className="review-document-label-suggestions"
          id={suggestionsId}
          ref={suggestionsRef}
          role="listbox"
          tabIndex={-1}
          onMouseDown={(event) => {
            event.preventDefault()
          }}
        >
          {matchingLabels.map((label, index) => (
            <li key={label} role="presentation">
              <button
                aria-selected={index === selectedIndex}
                className="review-document-label-suggestion"
                id={`${suggestionsId}-option-${String(index)}`}
                role="option"
                tabIndex={-1}
                type="button"
                onClick={() => {
                  addLabel(label)
                }}
              >
                {label}
              </button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  )
}
