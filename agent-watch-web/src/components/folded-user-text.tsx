import '#components/folded-user-text.css'

import {
  type FocusEvent,
  type ReactNode,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import { flushSync } from 'react-dom'

const MAX_UNFOLDED_LINES = 12
const FOLDED_LINES = 10

// The rows of the conversation are unmounted when another session is shown.
const openedKeys = new Set<string>()

// The body of a `<details>` the user opened does not make a message long.
function userOpenedHeight(content: Element): number {
  return Array.from(content.querySelectorAll('[data-user-opened]'))
    .filter(
      (body) => body.parentElement?.closest('[data-user-opened]') === null,
    )
    .reduce(
      (height, body) =>
        height +
        body.getBoundingClientRect().height +
        Number.parseFloat(getComputedStyle(body).marginTop),
      0,
    )
}

// The lowest position within `limit` that goes through no line of text.
function cutBetweenLines(content: Element, limit: number): number {
  const top = content.getBoundingClientRect().top
  const texts = document.createTreeWalker(content, NodeFilter.SHOW_TEXT)
  const range = document.createRange()
  const rects: DOMRect[] = []
  while (texts.nextNode() !== null) {
    range.selectNodeContents(texts.currentNode)
    rects.push(...range.getClientRects())
  }
  let cut = limit
  // From the bottom, so that moving the cut up checks the lines above it too.
  for (const rect of rects.sort((a, b) => b.top - a.top)) {
    if (rect.top - top < cut && rect.bottom - top > cut) cut = rect.top - top
  }
  return cut
}

export function FoldedUserText({
  storageKey,
  defaultOpen = false,
  children,
}: {
  // Keeps the message open across unmounts. A message without an id has none.
  storageKey?: string | undefined
  defaultOpen?: boolean
  children: ReactNode
}) {
  const contentId = useId()
  const clipRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(
    () =>
      defaultOpen || (storageKey !== undefined && openedKeys.has(storageKey)),
  )
  const [lines, setLines] = useState(0)

  // Writes to the DOM itself: the scroll position of the conversation is set
  // from its height in the layout effect of a parent, which runs before a
  // state update of this one is rendered.
  useLayoutEffect(() => {
    const clip = clipRef.current
    const button = buttonRef.current
    const content = clip?.firstElementChild
    if (clip === null || button === null || !content) return
    let isActive = true

    const measure = () => {
      const height = content.getBoundingClientRect().height
      // Nothing is laid out while the conversation is hidden.
      if (!isActive || height === 0) return
      const lineHeight = Number.parseFloat(getComputedStyle(content).lineHeight)
      // Layout snaps a line height down to 1/64 px, which adds up over lines.
      // Half a pixel more absorbs the rounding of the whole height.
      const count = Math.floor(
        (height - userOpenedHeight(content) + 0.5) /
          (Math.floor(lineHeight * 64) / 64),
      )
      const long = count > MAX_UNFOLDED_LINES
      button.hidden = !long
      const maxHeight =
        long && !open
          ? `${String(cutBetweenLines(content, lineHeight * FOLDED_LINES))}px`
          : ''
      clip.style.maxHeight = maxHeight
      // `clip` rather than `hidden`, which a focused link could scroll. Only
      // while folded, so that a focus outline at the edge is not cut.
      clip.style.overflowY = maxHeight === '' ? '' : 'clip'
      setLines(count)
    }

    measure()
    document.fonts.addEventListener('loadingdone', measure)
    const resizeObserver = new ResizeObserver(measure)
    resizeObserver.observe(content)
    return () => {
      isActive = false
      document.fonts.removeEventListener('loadingdone', measure)
      resizeObserver.disconnect()
    }
  }, [open])

  const changeOpen = (next: boolean) => {
    if (storageKey !== undefined) {
      if (next) openedKeys.add(storageKey)
      else openedKeys.delete(storageKey)
    }
    flushSync(() => {
      setOpen(next)
    })
  }

  const openForHiddenFocus = (event: FocusEvent<HTMLDivElement>) => {
    const clip = event.currentTarget
    const target = event.target
    // A click also focuses a link, one whose visible part was pressed.
    if (
      clip.style.maxHeight === '' ||
      !target.matches(':focus-visible') ||
      target.getBoundingClientRect().bottom <=
        clip.getBoundingClientRect().bottom
    ) {
      return
    }
    // The conversation follows its latest message unless it sees the user
    // change a height, which a focus moved by Tab does not tell it.
    target.dispatchEvent(new Event('change'))
    changeOpen(true)
    target.scrollIntoView({ block: 'nearest' })
  }

  const scrollerOfMessage = () =>
    buttonRef.current?.closest(
      '.conversation-scroll, .new-session-starting-timeline',
    )

  const unfold = () => {
    const scroller = scrollerOfMessage()
    const scrollTop = scroller?.scrollTop
    changeOpen(true)
    // Where the button or what follows it is the scroll anchor, the browser
    // scrolls to the end of the opened message.
    if (scroller && scrollTop !== undefined) scroller.scrollTop = scrollTop
  }

  const fold = () => {
    changeOpen(false)
    const message = buttonRef.current?.closest('.chat-user-group')
    const scroller = scrollerOfMessage()
    if (!message || !scroller) return
    // The band of an earlier message lies over the top of the conversation.
    const bandHeight =
      Number.parseFloat(
        getComputedStyle(message).getPropertyValue('--own-message-band-height'),
      ) || 0
    const hidden =
      message.getBoundingClientRect().top -
      scroller.getBoundingClientRect().top -
      bandHeight
    if (hidden < 0) scroller.scrollTop += hidden
  }

  return (
    <div className="folded-user-text">
      <div className="folded-user-text-body">
        <div
          ref={clipRef}
          id={contentId}
          className="folded-user-text-clip"
          onFocus={openForHiddenFocus}
        >
          {children}
        </div>
      </div>
      <button
        ref={buttonRef}
        className="folded-user-text-toggle"
        type="button"
        hidden={lines <= MAX_UNFOLDED_LINES}
        aria-controls={contentId}
        aria-expanded={open}
        onClick={() => {
          if (open) fold()
          else unfold()
        }}
      >
        {lines <= MAX_UNFOLDED_LINES ? null : (
          <>
            <span aria-hidden="true">{open ? '▾' : '▸'}</span>
            {open ? 'Show less' : `Show all ${String(lines)} lines`}
          </>
        )}
      </button>
    </div>
  )
}
