import type { MouseEvent } from 'react'

// Such a click is left to the browser, which opens the link elsewhere.
export function isModifiedClick(event: MouseEvent<HTMLAnchorElement>) {
  return (
    event.button !== 0 ||
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey
  )
}
