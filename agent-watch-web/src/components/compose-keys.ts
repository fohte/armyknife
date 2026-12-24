import { type KeyboardEvent as ReactKeyboardEvent } from 'react'

export function isImeKey(event: ReactKeyboardEvent) {
  return (
    event.nativeEvent.isComposing ||
    // Some browsers clear isComposing before dispatching the IME confirmation key.
    Reflect.get(event.nativeEvent, 'keyCode') === 229
  )
}

export function handleComposeEnter(
  event: ReactKeyboardEvent<HTMLTextAreaElement>,
  {
    isMobile,
    updateDraft,
    submit,
  }: {
    isMobile: boolean
    updateDraft: (draft: string) => void
    submit: () => void
  },
) {
  // The browser inserts the newline itself.
  if (isMobile || event.shiftKey) return
  event.preventDefault()
  if (!event.altKey) {
    submit()
    return
  }
  const textarea = event.currentTarget
  textarea.setRangeText(
    '\n',
    textarea.selectionStart,
    textarea.selectionEnd,
    'end',
  )
  updateDraft(textarea.value)
}
