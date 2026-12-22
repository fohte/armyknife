import type { MouseEvent } from 'react'

// Matches the clicks a link must leave to the browser, which opens it elsewhere.
export function isModifiedClick(event: MouseEvent<HTMLAnchorElement>) {
  return (
    event.button !== 0 ||
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey
  )
}
