import type { SyntheticEvent } from 'react'

// Tells a clickable container to leave the event to a link or button inside it.
// A sheet or hover card is portaled elsewhere, yet React still bubbles its
// events to the container.
export function belongsToAnotherControl({
  target,
  currentTarget,
}: SyntheticEvent) {
  return (
    target instanceof Element &&
    (!currentTarget.contains(target) || target.closest('a, button') !== null)
  )
}
