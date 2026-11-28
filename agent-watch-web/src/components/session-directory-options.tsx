import type { ReactNode } from 'react'

import { SessionDirectoryList } from '#components/session-directory-list'
import type { SessionDirectory } from '#new-session-api'

type SessionDirectoryOptionsProps = {
  directories: readonly SessionDirectory[]
  error?: string | null
  isLoading: boolean
  query: string
  autoFocus?: boolean
  activeIndex?: number
  now?: Date
  afterSearchInput?: ReactNode
  onQueryChange: (query: string) => void
  onSelect: (directory: SessionDirectory) => void
  onActiveIndexChange?: (index: number) => void
}

export function SessionDirectoryOptions({
  directories,
  error = null,
  isLoading,
  query,
  autoFocus = false,
  activeIndex = 0,
  now,
  afterSearchInput,
  onQueryChange,
  onSelect,
  onActiveIndexChange = () => {},
}: SessionDirectoryOptionsProps) {
  const currentTime = now ?? new Date()

  return (
    <div className="session-directory-options">
      <label className="session-directory-search">
        <span aria-hidden="true">⌕</span>
        <input
          aria-label="Search directories"
          autoFocus={autoFocus}
          autoComplete="off"
          onChange={(event) => {
            onQueryChange(event.currentTarget.value)
            onActiveIndexChange(0)
          }}
          placeholder="Search directories or enter a path"
          value={query}
        />
      </label>
      {afterSearchInput}
      <SessionDirectoryList
        activeIndex={activeIndex}
        directories={directories}
        error={error}
        idPrefix="session-directory"
        isLoading={isLoading}
        now={currentTime}
        onActiveIndexChange={onActiveIndexChange}
        onSelect={onSelect}
      />
    </div>
  )
}
