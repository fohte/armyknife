import { useEffect, useMemo, useRef } from 'react'

import { formatDirectoryName } from '#components/format-directory-name'
import { formatLastUsed } from '#components/format-last-used'
import { HighlightedText } from '#components/highlighted-text'
import { describeDirectory, searchedPath } from '#directory-search'
import type { SessionDirectory } from '#new-session-api'
import { parseSearchTerms, type SearchHit, searchHits } from '#palette-search'
import { joinMarked, mark, plain, sliceMarked } from '#search-highlight'

type SessionDirectoryListProps = {
  directories: readonly SessionDirectory[]
  // The input that `directories` were searched with.
  query?: string
  error?: string | null
  isLoading: boolean
  activeIndex: number
  idPrefix: string
  id?: string
  now?: Date
  focusStaysInInput?: boolean
  isMobile?: boolean
  onSelect: (directory: SessionDirectory) => void
  onActiveIndexChange: (index: number) => void
}

const SOURCES: ReadonlyArray<{
  source: SessionDirectory['source']
  label: string
}> = [
  { source: 'recent', label: 'RECENT' },
  { source: 'repo', label: 'PROJECTS' },
  { source: 'path', label: 'PATHS' },
]

function markPath(hits: readonly SearchHit[], path: string) {
  const searched = searchedPath(path)
  return joinMarked([
    plain(path.slice(0, path.length - searched.length)),
    mark(hits, searched),
  ])
}

function markDirectory(directory: SessionDirectory, query: string) {
  const { path, displayPath, source } = directory
  // A typed path that exists is listed without a search.
  const hits =
    source === 'path'
      ? []
      : searchHits(parseSearchTerms(query), describeDirectory(directory))
  const name = formatDirectoryName(path)
  // Not at the very end of a path with a trailing slash.
  const nameStart = path.lastIndexOf(name)
  return {
    name: sliceMarked(markPath(hits, path), nameStart, nameStart + name.length),
    path: markPath(hits, displayPath ?? path),
  }
}

export function SessionDirectoryList({
  directories,
  query = '',
  error = null,
  isLoading,
  activeIndex,
  idPrefix,
  id,
  now,
  focusStaysInInput = false,
  isMobile = false,
  onSelect,
  onActiveIndexChange,
}: SessionDirectoryListProps) {
  const currentTime = now ?? new Date()
  const listRef = useRef<HTMLDivElement>(null)
  // Kept across renders that only move the active row.
  const rows = useMemo(
    () =>
      directories.map((directory, index) => ({
        directory,
        index,
        marked: markDirectory(directory, query),
      })),
    [directories, query],
  )

  // A new list starts at its top, so that the heading above the first row shows.
  useEffect(() => {
    if (listRef.current !== null) listRef.current.scrollTop = 0
  }, [directories])

  useEffect(() => {
    listRef.current
      ?.querySelector<HTMLElement>('[aria-selected="true"]')
      ?.scrollIntoView({ block: 'nearest' })
  }, [activeIndex, directories])

  return (
    <div
      id={id}
      aria-label="Directories"
      className="session-directory-results"
      ref={listRef}
      role="listbox"
      // Chrome otherwise makes a scrolling list a tab stop.
      tabIndex={focusStaysInInput ? -1 : undefined}
    >
      {error !== null && !isLoading ? (
        <p className="session-directory-feedback" role="alert">
          {error}
        </p>
      ) : isLoading ? (
        <p className="session-directory-feedback" role="status">
          Loading directories…
        </p>
      ) : directories.length === 0 ? (
        <p className="session-directory-feedback">No matching directories</p>
      ) : (
        SOURCES.map(({ source, label }) => {
          const options = rows.filter(
            ({ directory }) => directory.source === source,
          )
          if (options.length === 0) return null
          return (
            <section className="session-directory-group" key={source}>
              <h2>{label}</h2>
              {options.map(({ directory, index, marked }) => {
                const lastUsed =
                  directory.source === 'recent' &&
                  directory.lastUsedAt !== undefined
                    ? formatLastUsed(directory.lastUsedAt, currentTime)
                    : null
                return (
                  <button
                    key={`${directory.source}:${directory.path}`}
                    id={`${idPrefix}-option-${String(index)}`}
                    aria-label={`Select directory ${directory.path}`}
                    aria-selected={activeIndex === index}
                    className="session-directory-option"
                    tabIndex={focusStaysInInput ? -1 : undefined}
                    onClick={() => {
                      onSelect(directory)
                    }}
                    onMouseDown={
                      focusStaysInInput
                        ? (event) => {
                            event.preventDefault()
                          }
                        : undefined
                    }
                    onMouseMove={() => {
                      onActiveIndexChange(index)
                    }}
                    role="option"
                    type="button"
                  >
                    <span className="session-directory-option-label">
                      <span className="session-directory-option-title">
                        <HighlightedText marked={marked.name} />
                      </span>{' '}
                      {isMobile ? null : (
                        <span className="session-directory-option-path">
                          <HighlightedText marked={marked.path} />
                        </span>
                      )}
                    </span>
                    {lastUsed === null ? null : (
                      <span className="session-directory-option-when">
                        {lastUsed}
                      </span>
                    )}
                  </button>
                )
              })}
            </section>
          )
        })
      )}
    </div>
  )
}
