// Scrolls the conversation with the wheel used on a part laid over it.
export function forwardWheel(scroll: HTMLElement | null, event: WheelEvent) {
  // Ctrl with the wheel zooms the page.
  if (scroll === null || event.ctrlKey) return
  // The listeners of the scroll container have to see the wheel too.
  scroll.dispatchEvent(new WheelEvent('wheel', event))
  scroll.scrollBy({ top: event.deltaY })
}
