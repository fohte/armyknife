import { type MouseEvent, type RefObject, useEffect } from 'react'

import { isConversationAtBottom } from '#components/conversation-scroll-anchor'
import {
  keepFieldFocused,
  useRevealedField,
} from '#components/use-pending-cards-layout'
import { useFocusedTextField } from '#mobile-layout'

// What the phone keyboard is open for: the reply, or a field of a card.
export type ConversationKeyboard = 'reply' | 'card'

// Every other field (the title, dialogs, sheets, other tabs) leaves the screen
// as it is.
function keyboardOf(field: HTMLElement): ConversationKeyboard | null {
  const area = field.closest(
    'dialog, [role="dialog"], .conversation-composer, .conversation-scroll, .pending-cards',
  )
  if (area === null) return null
  if (area.matches('.conversation-composer')) return 'reply'
  return area.matches('.conversation-scroll, .pending-cards') ? 'card' : null
}

// Keeps the focus on a press inside the card of the focused field, outside of
// which a press still closes the keyboard.
export function keepCardFieldFocused(event: MouseEvent) {
  if (
    event.target instanceof Node &&
    document.activeElement?.closest('article')?.contains(event.target) === true
  ) {
    keepFieldFocused(event)
  }
}

type UseConversationKeyboardOptions = {
  isMobile: boolean
  paneRef: RefObject<HTMLElement | null>
  scrollRef: RefObject<HTMLDivElement | null>
  resumeFollowingLatest: () => void
  // Stands for the focused phone field, for states that need the keyboard up.
  defaultTypingIn: ConversationKeyboard | undefined
}

export function useConversationKeyboard({
  isMobile,
  paneRef,
  scrollRef,
  resumeFollowingLatest,
  defaultTypingIn,
}: UseConversationKeyboardOptions): ConversationKeyboard | null {
  const focused = useFocusedTextField(isMobile, (field) =>
    paneRef.current?.contains(field) === true ? keyboardOf(field) : null,
  )
  const keyboard = defaultTypingIn ?? focused

  // Revealing a card scrolls away from the latest message, which closing the
  // keyboard goes back to unless the user has scrolled since.
  useEffect(() => {
    const scroll = scrollRef.current
    if (
      keyboard !== 'card' ||
      scroll === null ||
      !isConversationAtBottom(scroll)
    ) {
      return
    }
    let scrolled = false
    const markScrolled = () => {
      scrolled = true
    }
    scroll.addEventListener('touchmove', markScrolled)
    scroll.addEventListener('wheel', markScrolled)
    return () => {
      scroll.removeEventListener('touchmove', markScrolled)
      scroll.removeEventListener('wheel', markScrolled)
      if (!scrolled) resumeFollowingLatest()
    }
  }, [keyboard, resumeFollowingLatest, scrollRef])
  useRevealedField(scrollRef, keyboard === 'card')

  return keyboard
}
