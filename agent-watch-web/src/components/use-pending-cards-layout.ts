import { type RefObject, useLayoutEffect, useRef } from 'react'

export const OPENED_TRIGGER = '.pending-card-row-trigger[aria-expanded="true"]'

// The open list may grow to the top of the conversation column, which CSS
// cannot tell from where the list ends.
export function useRoomAboveLine(
  slotRef: RefObject<HTMLElement | null>,
  active: boolean,
  revealField: boolean,
) {
  const revealedRoomRef = useRef<number | null>(null)
  // Without dependencies, since bands come and go around the list.
  useLayoutEffect(() => {
    if (!revealField) revealedRoomRef.current = null
    const slot = slotRef.current
    const root = slot?.parentElement
    const column = root?.parentElement
    if (!active || slot == null || column == null) return
    const update = () => {
      const room =
        slot.getBoundingClientRect().bottom - column.getBoundingClientRect().top
      slot.style.setProperty('--pending-cards-room', `${String(room)}px`)
      // Only on a change of room, so that other renders leave the list where
      // the user scrolled it.
      if (revealField && revealedRoomRef.current !== room) {
        revealedRoomRef.current = room
        // Puts the comment field and its buttons right above the keyboard.
        document.activeElement
          ?.closest('.pending-card-body')
          ?.scrollIntoView({ block: 'end' })
      }
    }
    // A frame later, as resizing the list from the callback itself would make
    // the observer report a loop.
    let frame = 0
    const observer = new ResizeObserver(() => {
      window.cancelAnimationFrame(frame)
      frame = window.requestAnimationFrame(update)
    })
    for (const element of [column, ...column.children]) {
      if (element !== root) observer.observe(element)
    }
    update()
    return () => {
      window.cancelAnimationFrame(frame)
      observer.disconnect()
    }
  })
}

export function useOpenedRowInView(
  listRef: RefObject<HTMLElement | null>,
  openedKey: string | null | undefined,
) {
  useLayoutEffect(() => {
    if (openedKey == null) return
    listRef.current
      ?.querySelector(OPENED_TRIGGER)
      ?.closest('.pending-card-row')
      ?.scrollIntoView({ block: 'nearest' })
  }, [listRef, openedKey])
}
