import { useEffect, useRef, useState } from 'react'

import {
  type ConversationView,
  createConversationViewReader,
} from '#components/conversation-position'
import { forwardWheel } from '#components/forward-wheel'
import { observeConversation } from '#components/observe-conversation'
import { OwnMessageTicks } from '#components/own-message-ticks'
import type {
  OwnMessageSource,
  useOwnMessageMove,
} from '#components/use-own-message-move'
import { useTicksShownWhileScrolling } from '#components/use-ticks-shown-while-scrolling'

// Holds the state of the ticks so that scrolling and pointing render nothing
// else.
export function ConversationOwnMessageTicks({
  scrollRef,
  source,
  count,
  move,
  isMobile,
}: {
  isMobile: boolean
  scrollRef: { current: HTMLDivElement | null }
  source: OwnMessageSource
  count: number
  move: ReturnType<typeof useOwnMessageMove>
}) {
  const [view, setView] = useState<ConversationView | null>(null)
  const [pointed, setPointed] = useState<number | null>(null)
  const latestRef = useRef({ source, count })
  latestRef.current = { source, count }
  const scheduleRef = useRef<() => void>(() => undefined)
  const { shown, hold } = useTicksShownWhileScrolling(scrollRef, isMobile)
  const drawn = view !== null && source.complete

  // Ticks that go away under a finger never hear it lift.
  useEffect(() => {
    if (drawn) return
    hold(false)
    setPointed(null)
  }, [drawn, hold])

  useEffect(() => {
    const scroll = scrollRef.current
    if (scroll === null) return
    const reader = createConversationViewReader()
    let frame: number | null = null
    const update = () => {
      frame = null
      const { source, count } = latestRef.current
      const next = reader.read(scroll, source, count)
      setView((previous) =>
        previous !== null &&
        next !== null &&
        previous.from === next.from &&
        previous.to === next.to
          ? previous
          : next,
      )
      if (next === null) setPointed(null)
    }
    // Measures once per frame however much happens in it.
    const schedule = (mutated?: boolean) => {
      if (mutated === true) reader.forget()
      frame ??= window.requestAnimationFrame(update)
    }
    const unobserve = observeConversation(scroll, schedule)
    if (unobserve === null) return
    scheduleRef.current = schedule
    schedule()
    return () => {
      unobserve()
      if (frame !== null) window.cancelAnimationFrame(frame)
      scheduleRef.current = () => undefined
    }
  }, [scrollRef])

  // A list that arrives may show the ticks without a change of the page.
  useEffect(() => {
    scheduleRef.current()
  }, [
    count,
    source.head,
    source.prefix,
    source.latest,
    source.complete,
    source.gap,
  ])

  if (view === null || !source.complete) return null
  return (
    <OwnMessageTicks
      count={count}
      prefix={source.prefix}
      latest={source.latest}
      view={view}
      pointed={pointed}
      onPoint={setPointed}
      onSelect={(entry) => {
        if (!source.linkOpening) move.moveTo(entry)
      }}
      onWheel={(event) => {
        forwardWheel(scrollRef.current, event)
      }}
      isMobile={isMobile}
      shown={shown}
      onHold={hold}
    />
  )
}
