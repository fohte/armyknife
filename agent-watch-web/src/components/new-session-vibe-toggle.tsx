// For `.new-session-popup`, which the note uses.
import '#components/new-session-settings.css'
import '#components/new-session-vibe-toggle.css'

import { Popover, PopoverContent, PopoverTrigger } from '@fohte/ui/popover'
import { Zap } from 'lucide-react'
import { useRef } from 'react'
import { flushSync } from 'react-dom'

import type {
  NewSessionVibeAccess,
  NewSessionVibeNote,
} from '#use-new-session-vibe'
import { vibeModeOnDescription } from '#vibe-mode'

type NewSessionVibeToggleProps = {
  on: boolean
  access: NewSessionVibeAccess
  note: NewSessionVibeNote | null
  directoryName: string
  place: 'palette' | 'pane'
  isMobile?: boolean
  disabled?: boolean
  onPress: () => void
  onDismissNote: () => void
  onRetry: () => void
}

function noteText(note: NewSessionVibeNote, directoryName: string) {
  switch (note) {
    case 'on':
      return vibeModeOnDescription(directoryName)
    case 'denied':
      return `${directoryName} does not allow vibe mode. Change the repository setting to allow it.`
    case 'turned-off':
      return `Turned off vibe mode: ${directoryName} does not allow it.`
    case 'failed':
      return `Could not check whether ${directoryName} allows vibe mode. Starts with vibe mode off.`
  }
}

export function NewSessionVibeToggle({
  on,
  access,
  note,
  directoryName,
  place,
  isMobile = false,
  disabled = false,
  onPress,
  onDismissNote,
  onRetry,
}: NewSessionVibeToggleProps) {
  const buttonRef = useRef<HTMLButtonElement>(null)
  const state = on ? 'on' : access === 'allowed' ? 'off' : access
  // In the palette the button wraps to the left end of the second row.
  const opensRight = place === 'palette' && !isMobile

  return (
    <Popover
      // The trigger's own press only runs `onPress`, which decides the note.
      onOpenChange={(open, details) => {
        if (!open && details.reason !== 'trigger-press') onDismissNote()
      }}
      open={note !== null}
    >
      <PopoverTrigger
        aria-label="Vibe mode"
        aria-pressed={on}
        className={`new-session-vibe is-${state}${isMobile ? ' is-mobile' : ''}`}
        disabled={disabled}
        onClick={onPress}
        ref={buttonRef}
        type="button"
      >
        <Zap
          aria-hidden="true"
          fill={on ? 'currentColor' : 'none'}
          size={13}
          strokeWidth={2}
        />
        <span>{on ? 'Vibe on' : 'Vibe off'}</span>
      </PopoverTrigger>
      {note === null ? null : (
        <PopoverContent
          align={opensRight ? 'start' : 'end'}
          alignOffset={isMobile ? -30 : 0}
          aria-label="Vibe mode"
          className={`new-session-popup new-session-vibe-note${note === 'failed' ? ' is-failed' : ''}${isMobile ? ' is-mobile' : ''}`}
          data-covers-focus-traps=""
          initialFocus={false}
          sideOffset={6}
        >
          <p role={note === 'failed' ? 'alert' : 'status'}>
            {noteText(note, directoryName)}
          </p>
          {note === 'failed' ? (
            <button
              onClick={() => {
                // The note and its Retry are about to disappear.
                buttonRef.current?.focus()
                flushSync(onRetry)
              }}
              type="button"
            >
              Retry
            </button>
          ) : null}
        </PopoverContent>
      )}
    </Popover>
  )
}
