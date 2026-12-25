import { type RefObject, useEffect, useLayoutEffect } from 'react'

const SCROLLER_SELECTOR = '.new-session-panel-body'
const SKILL_LIST_MAX_HEIGHT = 320
const SKILL_LIST_MIN_HEIGHT = 120

// Grows the field with its text. The whole form scrolls, so the field has no
// scroll of its own.
export function resizeMessageField(input: HTMLTextAreaElement) {
  const scroller = input.closest(SCROLLER_SELECTOR)
  const top = scroller?.scrollTop ?? 0
  input.style.height = 'auto'
  input.style.height = `${String(input.scrollHeight)}px`
  if (scroller === null) return
  // The collapse above moves the scroll position.
  scroller.scrollTop = top
  // The browser scrolled to the caret before the field grew.
  if (
    document.activeElement === input &&
    input.selectionStart === input.value.length
  ) {
    input.closest('.composer-box')?.scrollIntoView({ block: 'nearest' })
  }
}

export function useNewSessionMessageLayout(
  inputRef: RefObject<HTMLTextAreaElement | null>,
  skillListRef: RefObject<HTMLUListElement | null>,
  message: string,
  choosingDirectory: boolean,
) {
  useEffect(() => {
    if (inputRef.current !== null) resizeMessageField(inputRef.current)
  }, [inputRef, message, choosingDirectory])

  // The skill list opens above the field, where the form's top edge would cut
  // it. It overlaps the field when too little is left above.
  useLayoutEffect(() => {
    const list = skillListRef.current
    const scroller = list?.closest(SCROLLER_SELECTOR)
    const box = list?.closest('.composer-box')
    if (!list || !scroller || !box) return
    const space =
      box.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 8
    const height = Math.min(
      SKILL_LIST_MAX_HEIGHT,
      Math.max(SKILL_LIST_MIN_HEIGHT, space),
    )
    list.style.maxHeight = `${String(height)}px`
    list.style.bottom = `calc(100% + ${String(4 - Math.max(0, height - space))}px)`
  })
}
