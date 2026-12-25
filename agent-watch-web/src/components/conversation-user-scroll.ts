// Tells the scrolls of the user apart from those the page makes.

export const userScrollKeys: readonly string[] = [
  'ArrowDown',
  'ArrowUp',
  'End',
  'Home',
  'PageDown',
  'PageUp',
  ' ',
]

// The keys that still scroll with ⌘ or Ctrl held.
const modifiedScrollKeys: readonly string[] = [
  'ArrowDown',
  'ArrowUp',
  'End',
  'Home',
]

// Calls `onUserScroll` on the input that scrolls `scroll`. The `scroll` event
// would also report the scrolls made to move or to keep the place.
export function subscribeUserScroll(
  scroll: HTMLElement,
  onUserScroll: () => void,
) {
  const onWheel = (event: WheelEvent) => {
    if (!event.ctrlKey) onUserScroll()
  }
  const onKeyDown = (event: KeyboardEvent) => {
    if (
      event.altKey ||
      !(
        event.ctrlKey || event.metaKey ? modifiedScrollKeys : userScrollKeys
      ).includes(event.key) ||
      (event.target instanceof Element &&
        event.target.closest(
          event.key === ' '
            ? 'input, textarea, select, button, summary, [contenteditable]'
            : 'input, textarea, select, [contenteditable]',
        ) !== null)
    ) {
      return
    }
    onUserScroll()
  }
  // A press on the scrollbar.
  const onPointerDown = (event: PointerEvent) => {
    if (event.target === scroll && event.offsetX >= scroll.clientWidth) {
      onUserScroll()
    }
  }
  scroll.addEventListener('wheel', onWheel, { passive: true })
  scroll.addEventListener('touchmove', onUserScroll, { passive: true })
  scroll.addEventListener('keydown', onKeyDown)
  scroll.addEventListener('pointerdown', onPointerDown)

  return () => {
    scroll.removeEventListener('wheel', onWheel)
    scroll.removeEventListener('touchmove', onUserScroll)
    scroll.removeEventListener('keydown', onKeyDown)
    scroll.removeEventListener('pointerdown', onPointerDown)
  }
}
