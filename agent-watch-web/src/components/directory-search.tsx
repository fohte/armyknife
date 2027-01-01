import '#components/directory-search.css'

import { Search } from 'lucide-react'
import { useId, useState } from 'react'

import { handleAttachmentPaste } from '#components/attachment-preview-list'
import { isImeKey } from '#components/compose-keys'
import { SessionDirectoryList } from '#components/session-directory-list'
import type { SessionDirectory } from '#new-session-api'
import type { NewSessionState } from '#use-new-session'

type DirectorySearchProps = {
  state: NewSessionState
  isMobile?: boolean
  autoFocus?: boolean
  now?: Date
  onSelect: (directory: SessionDirectory) => void
}

export function DirectorySearch({
  state,
  isMobile = false,
  autoFocus = false,
  now,
  onSelect,
}: DirectorySearchProps) {
  const id = useId()
  const listId = `${id}-list`
  const [activeIndex, setActiveIndex] = useState(0)

  return (
    <div className="directory-search">
      <div className="directory-search-bar">
        <div className="directory-search-box">
          <Search aria-hidden="true" size={15} />
          <input
            aria-activedescendant={
              state.directories[activeIndex] === undefined
                ? undefined
                : `${id}-option-${String(activeIndex)}`
            }
            aria-controls={listId}
            aria-expanded="true"
            aria-label="Directory"
            autoComplete="off"
            autoFocus={autoFocus}
            onChange={(event) => {
              state.setDirectoryQuery(event.currentTarget.value)
              setActiveIndex(0)
            }}
            onKeyDown={(event) => {
              if (isImeKey(event)) return
              if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                event.preventDefault()
                const next = activeIndex + (event.key === 'ArrowDown' ? 1 : -1)
                setActiveIndex(
                  Math.max(0, Math.min(state.directories.length - 1, next)),
                )
                return
              }
              if (event.key !== 'Enter') return
              event.preventDefault()
              if (event.shiftKey || event.altKey) return
              const directory = state.directories[activeIndex]
              if (directory !== undefined) onSelect(directory)
            }}
            onPaste={(event) => {
              handleAttachmentPaste(event, state.addAttachments)
            }}
            placeholder={
              isMobile
                ? 'Search directories'
                : 'Search directories or enter a path'
            }
            role="combobox"
            value={state.directoryQuery}
          />
        </div>
      </div>
      <SessionDirectoryList
        activeIndex={activeIndex}
        directories={state.directories}
        error={state.directoryError}
        focusStaysInInput
        id={listId}
        idPrefix={id}
        isLoading={state.isLoadingDirectories}
        isMobile={isMobile}
        query={state.directoryQuery}
        {...(now === undefined ? {} : { now })}
        onActiveIndexChange={setActiveIndex}
        onSelect={onSelect}
      />
    </div>
  )
}
