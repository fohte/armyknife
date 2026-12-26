import { useCallback, useLayoutEffect, useRef } from 'react'

import { subscribeUserScroll } from '#components/conversation-user-scroll'
import { watchConversationPosition } from '#components/use-away-from-latest'
import { isEditableElement } from '#mobile-layout'

const HIDE_AFTER_PX = 10
const SHOW_AFTER_PX = 24
const END_PX = 24
// How long after an input, or after the last scroll of its momentum, a scroll is
// taken as the user's.
const LINGER_MS = 1000

type UseConversationReadingOptions = {
  paneRef: { current: HTMLElement | null }
  scrollRef: { current: HTMLDivElement | null }
  isMobile: boolean
  // Keeps the bars shown.
  pinned: boolean
  // Opening, closing or changing any of these shows the bars and counts anew.
  keyboard: string | null
  sessionId: string
  subscribeMoves: (listener: () => void) => () => void
  // Stands for a conversation scrolled down, for stories.
  defaultReading: boolean
}

// The last child on screen. Scrolls are measured from it, so that older
// messages added above do not count as one.
function anchorOf(scroll: HTMLElement, top: number): HTMLElement | null {
  for (let index = scroll.children.length - 1; index >= 0; index -= 1) {
    const child = scroll.children[index]
    if (
      child instanceof HTMLElement &&
      child.offsetTop < top + scroll.clientHeight
    ) {
      return child
    }
  }
  return null
}

// Hides the header and everything below the conversation of the phone while the
// user reads down. The pane takes `data-reading` outside of React, so that no
// scroll renders the conversation.
export function useConversationReading({
  paneRef,
  scrollRef,
  isMobile,
  pinned,
  keyboard,
  sessionId,
  subscribeMoves,
  defaultReading,
}: UseConversationReadingOptions) {
  const hideListenersRef = useRef(new Set<() => void>())
  const subscribeHide = useCallback((listener: () => void) => {
    hideListenersRef.current.add(listener)
    return () => {
      hideListenersRef.current.delete(listener)
    }
  }, [])

  useLayoutEffect(() => {
    const pane = paneRef.current
    const scroll = scrollRef.current
    const area = scroll?.parentElement
    const body = area?.parentElement
    if (
      pane === null ||
      scroll === null ||
      area == null ||
      body == null ||
      !isMobile ||
      pinned ||
      keyboard !== null
    ) {
      return
    }
    const header = () =>
      pane.querySelector<HTMLElement>(':scope > .conversation-header')
    const below = () =>
      body.getBoundingClientRect().bottom - area.getBoundingClientRect().bottom
    const setBelow = () => {
      pane.style.setProperty(
        '--conversation-reading-below',
        `${String(below())}px`,
      )
    }
    const isReading = () => pane.dataset['reading'] === 'true'
    const distanceToEnd = () =>
      scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight
    const atEitherEnd = () =>
      scroll.scrollTop <= END_PX || distanceToEnd() <= END_PX
    // What the conversation gains by hiding. The header keeps the safe area.
    const gain = () => {
      const top = header()
      return (
        below() +
        (top === null
          ? 0
          : top.offsetHeight -
            Number.parseFloat(getComputedStyle(top).paddingTop))
      )
    }
    const hide = () => {
      // What closes here changes the height below the conversation.
      for (const listener of hideListenersRef.current) listener()
      setBelow()
      pane.dataset['reading'] = 'true'
    }
    // Without the attribute the bars are back with no motion.
    const reset = () => {
      delete pane.dataset['reading']
      pane.style.removeProperty('--conversation-reading-below')
    }

    if (defaultReading) {
      hide()
      const unwatch = watchConversationPosition(scroll, setBelow)
      return () => {
        unwatch?.()
        reset()
      }
    }

    let userUntil = -Infinity
    // How far the user has gone against the state of the bars: down from the
    // highest place while shown, up from the lowest while hidden.
    let travel = 0
    let anchor: HTMLElement | null = null
    // The scroll position relative to the anchor.
    let position = 0
    const show = () => {
      if (!isReading()) return
      pane.dataset['reading'] = 'false'
      travel = 0
    }
    // Leaves out the bounce past either end.
    const scrollTop = () =>
      Math.max(
        0,
        Math.min(scroll.scrollTop, scroll.scrollHeight - scroll.clientHeight),
      )
    const measure = () => {
      const top = scrollTop()
      const moved =
        anchor?.isConnected === true ? top - anchor.offsetTop - position : 0
      anchor = anchorOf(scroll, top)
      position = top - (anchor?.offsetTop ?? 0)
      return moved
    }
    measure()

    const onScroll = () => {
      const now = performance.now()
      const byUser = now <= userUntil
      if (byUser) userUntil = now + LINGER_MS
      const moved = measure()
      if (atEitherEnd()) {
        show()
        travel = 0
        return
      }
      if (!byUser) {
        travel = 0
        return
      }
      const reading = isReading()
      travel = Math.max(0, travel + (reading ? -moved : moved))
      if (reading) {
        if (travel >= SHOW_AFTER_PX) show()
        return
      }
      if (travel <= HIDE_AFTER_PX) return
      const focused = document.activeElement
      if (isEditableElement(focused) && pane.contains(focused)) return
      // Hidden this close to the end, the bars would be at the end at once.
      if (distanceToEnd() <= Math.ceil(gain()) + END_PX) return
      hide()
      travel = 0
    }
    const stopUserScroll = () => {
      userUntil = -Infinity
    }
    const onFocus = (event: FocusEvent) => {
      const target = event.target
      if (
        !(target instanceof Node) ||
        !(
          header()?.contains(target) === true ||
          (body.contains(target) && !area.contains(target))
        )
      ) {
        return
      }
      reset()
      travel = 0
    }

    const unsubscribeScroll = subscribeUserScroll(scroll, () => {
      userUntil = performance.now() + LINGER_MS
    })
    const unsubscribeMoves = subscribeMoves(stopUserScroll)
    // A new touch or a press ends the scroll of the user, and what moves the
    // conversation next is the page.
    pane.addEventListener('touchstart', stopUserScroll, {
      capture: true,
      passive: true,
    })
    pane.addEventListener('click', stopUserScroll, true)
    pane.addEventListener('focusin', onFocus)
    scroll.addEventListener('scroll', onScroll, { passive: true })
    // Added after `onScroll`, which has to count a scroll before this hears it.
    const unwatch = watchConversationPosition(scroll, () => {
      // Content that changes size moves the anchor with no scroll.
      measure()
      if (!isReading()) return
      if (atEitherEnd()) show()
      else setBelow()
    })
    return () => {
      unsubscribeScroll()
      unsubscribeMoves()
      pane.removeEventListener('touchstart', stopUserScroll, true)
      pane.removeEventListener('click', stopUserScroll, true)
      pane.removeEventListener('focusin', onFocus)
      scroll.removeEventListener('scroll', onScroll)
      unwatch?.()
      reset()
    }
  }, [
    paneRef,
    scrollRef,
    isMobile,
    pinned,
    keyboard,
    sessionId,
    subscribeMoves,
    defaultReading,
  ])

  return { subscribeHide }
}
