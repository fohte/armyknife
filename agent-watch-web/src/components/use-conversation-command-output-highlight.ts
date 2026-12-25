import { useEffect, useRef } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import type { ChatItem } from '#types'

type UseConversationCommandOutputHighlightOptions = {
  onMove: () => void
  loading: boolean
  messages: readonly ChatItem[]
  scrollRef: { current: HTMLDivElement | null }
  sessionId: string
}

export function useConversationCommandOutputHighlight({
  onMove,
  loading,
  messages,
  scrollRef,
  sessionId,
}: UseConversationCommandOutputHighlightOptions) {
  const feedback = useOptionalAsyncActionFeedback()
  const timer = useRef<number | null>(null)
  const action = feedback?.actions.find(
    (candidate) =>
      feedback.pendingCommandOutputActionIds.includes(candidate.id) &&
      candidate.kind === 'command' &&
      candidate.sessionId === sessionId,
  )

  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current)
    },
    [],
  )
  useEffect(() => {
    if (loading || action === undefined) return
    // A failure without a result message only opens its conversation. A request
    // left pending would keep bringing the user back to it.
    if (action.commandOutputIndex === undefined) {
      feedback?.consumeCommandOutput(action.id)
      return
    }

    const target = scrollRef.current?.querySelector<HTMLElement>(
      `[data-command-result="true"][data-conversation-index="${String(action.commandOutputIndex)}"]`,
    )
    if (target === undefined || target === null) return

    onMove()
    target.dataset['commandOutputHighlighted'] = 'true'
    target.scrollIntoView({ behavior: 'smooth', block: 'center' })
    if (timer.current !== null) window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => {
      delete target.dataset['commandOutputHighlighted']
      timer.current = null
    }, 1_500)
    feedback?.consumeCommandOutput(action.id)
  }, [action, feedback, loading, messages, onMove, scrollRef])
}
