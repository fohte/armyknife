import { useEffect, useRef } from 'react'

import { formatDirectoryName } from '#components/format-directory-name'
import { formatLastUsed } from '#components/format-last-used'
import type { SessionDirectory } from '#new-session-api'

type SessionDirectoryListProps = {
  directories: readonly SessionDirectory[]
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

export function SessionDirectoryList({
  directories,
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
          const options = directories.filter(
            (directory) => directory.source === source,
          )
          if (options.length === 0) return null
          return (
            <section className="session-directory-group" key={source}>
              <h2>{label}</h2>
              {options.map((directory) => {
                const index = directories.indexOf(directory)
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
                        {formatDirectoryName(directory.path)}
                      </span>{' '}
                      {isMobile ? null : (
                        <span className="session-directory-option-path">
                          {directory.displayPath ?? directory.path}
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
