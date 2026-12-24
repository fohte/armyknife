import { Result } from 'neverthrow'
import { useSyncExternalStore } from 'react'
import { flushSync } from 'react-dom'

import { isConversationAtBottom } from '#components/conversation-scroll-anchor'

const PINNED_KEY = 'agent-watch:session-info-pinned'
const WIDTH_KEY = 'agent-watch:session-info-width'
const WIDE_QUERY = '(min-width: 1200px)'
const DEFAULT_WIDTH = 340
export const SESSION_INFO_MIN_WIDTH = 280

export type SessionInfoLayout = {
  pinned: boolean
  // Whether the window has room for a pinned column.
  wide: boolean
  width: number
  onPinnedChange: (pinned: boolean) => void
  onWidthChange: (width: number) => void
}

// Values the storage refused, which last until the page is reloaded.
const unsaved = new Map<string, string>()
const listeners = new Set<() => void>()

function read(key: string) {
  return (
    unsaved.get(key) ??
    Result.fromThrowable(() => window.localStorage.getItem(key))().unwrapOr(
      null,
    )
  )
}

const isPinned = () => read(PINNED_KEY) === 'true'
const isWide = () => window.matchMedia(WIDE_QUERY).matches
function readWidth() {
  const width = Number(read(WIDTH_KEY))
  return width >= SESSION_INFO_MIN_WIDTH ? width : DEFAULT_WIDTH
}

// Returns a function that puts the conversation back where it was being read.
// Not every engine anchors the scroll, and one that does can move off the bottom.
function holdReadingPosition(conversation: HTMLDivElement) {
  const atBottom = isConversationAtBottom(conversation)
  const top = conversation.getBoundingClientRect().top
  const firstShown = (parent: Element) =>
    [...parent.children].find(
      (child) => child.getBoundingClientRect().bottom > top,
    )
  let anchor: Element | undefined
  for (let next = firstShown(conversation); next; next = firstShown(next)) {
    anchor = next
  }
  const anchorTop = anchor?.getBoundingClientRect().top ?? 0
  return () => {
    if (atBottom) {
      conversation.scrollTop = conversation.scrollHeight
    } else if (anchor?.isConnected === true) {
      conversation.scrollTop += anchor.getBoundingClientRect().top - anchorTop
    }
  }
}

function write(key: string, value: string) {
  // The width of an overlaid column never rewraps the conversation.
  const restores =
    key === WIDTH_KEY && !isPinned()
      ? []
      : [
          ...document.querySelectorAll<HTMLDivElement>('.conversation-scroll'),
        ].map(holdReadingPosition)
  flushSync(() => {
    Result.fromThrowable(() => {
      window.localStorage.setItem(key, value)
    })().match(
      () => unsaved.delete(key),
      () => unsaved.set(key, value),
    )
    for (const listener of listeners) listener()
  })
  for (const restore of restores) restore()
}

function subscribe(listener: () => void) {
  const query = window.matchMedia(WIDE_QUERY)
  listeners.add(listener)
  query.addEventListener('change', listener)
  return () => {
    listeners.delete(listener)
    query.removeEventListener('change', listener)
  }
}

const onPinnedChange = (pinned: boolean) => {
  write(PINNED_KEY, String(pinned))
}
const onWidthChange = (width: number) => {
  write(WIDTH_KEY, String(width))
}

export function useSessionInfoLayout(): SessionInfoLayout {
  return {
    pinned: useSyncExternalStore(subscribe, isPinned, () => false),
    wide: useSyncExternalStore(subscribe, isWide, () => false),
    width: useSyncExternalStore(subscribe, readWidth, () => DEFAULT_WIDTH),
    onPinnedChange,
    onWidthChange,
  }
}

// For ⌘.. Returns false when no pinned column is on screen.
export function unpinSessionInfo() {
  if (
    !isPinned() ||
    !isWide() ||
    document.querySelector('.web-ui-pane[data-full-screen]') !== null
  ) {
    return false
  }
  onPinnedChange(false)
  return true
}
