import '#components/directory-field.css'

import { Folder } from 'lucide-react'
import { useRef } from 'react'
import { flushSync } from 'react-dom'

import { isImeKey } from '#components/compose-keys'
import { DirectorySearch } from '#components/directory-search'
import { formatDirectoryName } from '#components/format-directory-name'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import type { SessionDirectory } from '#new-session-api'
import type { NewSessionState } from '#use-new-session'

type DirectoryFieldProps = {
  state: NewSessionState
  directory: SessionDirectory
  open: boolean
  disabled?: boolean
  isMobile?: boolean
  now?: Date
  onOpenChange: (open: boolean) => void
  onSelect: (directory: SessionDirectory) => void
}

export function DirectoryField({
  state,
  directory,
  open,
  disabled = false,
  isMobile = false,
  now,
  onOpenChange,
  onSelect,
}: DirectoryFieldProps) {
  const containerRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const close = () => {
    state.setDirectoryQuery('')
    onOpenChange(false)
  }
  useDismissableLayer(open, close, [containerRef])

  return (
    <div
      className="directory-field"
      onBlur={(event) => {
        // A blur without a destination, such as hiding the phone keyboard,
        // keeps the search open.
        const next = event.relatedTarget
        if (open && next !== null && !event.currentTarget.contains(next))
          close()
      }}
      onKeyDown={(event) => {
        if (!open || event.key !== 'Escape' || isImeKey(event)) return
        event.preventDefault()
        // Escape here leaves the search without closing New session.
        event.stopPropagation()
        flushSync(close)
        buttonRef.current?.focus()
      }}
      ref={containerRef}
    >
      <span className="directory-field-label">Directory</span>
      {open ? (
        <DirectorySearch
          autoFocus
          isMobile={isMobile}
          {...(now === undefined ? {} : { now })}
          onSelect={onSelect}
          state={state}
        />
      ) : (
        <button
          aria-label={`Change directory, currently ${directory.path}`}
          className="directory-field-button"
          disabled={disabled}
          onClick={() => {
            state.setDirectoryQuery('')
            onOpenChange(true)
          }}
          ref={buttonRef}
          type="button"
        >
          <Folder aria-hidden="true" size={15} />
          <span className="directory-field-path is-monospace">
            {formatDirectoryName(directory.path)}
          </span>
          <span className="directory-field-change">Change</span>
        </button>
      )}
    </div>
  )
}
