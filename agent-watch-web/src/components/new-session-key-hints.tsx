// What the keys do where the focus is.
export type NewSessionKeyHintMode =
  | 'choose'
  | 'retry'
  | 'locked'
  | 'message'
  | 'start'
  | 'toggle'
  | 'open'
  | 'next'

const CLOSE = ['Esc', 'Close'] as const
const NEXT = ['Tab', 'Next field'] as const

const HINTS: Record<
  NewSessionKeyHintMode,
  readonly (readonly [string, string])[]
> = {
  choose: [['↑↓', 'Move'], ['↵', 'Choose'], CLOSE],
  retry: [['Tab', 'Retry'], CLOSE],
  locked: [CLOSE],
  message: [['↵', 'Start'], ['⇧↵ / ⌥↵', 'New line'], NEXT, CLOSE],
  start: [['↵', 'Start'], CLOSE],
  toggle: [['Space', 'Toggle'], NEXT, CLOSE],
  open: [['Space', 'Open'], NEXT, CLOSE],
  next: [NEXT, CLOSE],
}

export function newSessionKeyHintModeOf(
  target: Element,
): NewSessionKeyHintMode | null {
  if (target.matches('textarea')) return 'message'
  if (target.matches('.composer-send-button')) return 'start'
  if (target.matches('input[type="checkbox"]')) return 'toggle'
  if (
    target.matches(
      '.composer-attachment-remove, .composer-attachment-image-trigger, .new-session-restored-notice button',
    )
  ) {
    return 'next'
  }
  if (
    target.matches(
      '.directory-field-button, .composer-add-button, .new-session-setting, select',
    )
  ) {
    return 'open'
  }
  return null
}

export function NewSessionKeyHints({ mode }: { mode: NewSessionKeyHintMode }) {
  return (
    <div
      aria-label="Keyboard shortcuts"
      className="new-session-panel-key-hints"
    >
      {HINTS[mode].map(([key, label]) => (
        <span key={key}>
          <kbd>{key}</kbd> {label}
        </span>
      ))}
    </div>
  )
}
