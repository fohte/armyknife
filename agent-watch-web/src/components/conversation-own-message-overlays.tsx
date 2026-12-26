import { ConversationOwnMessageBand } from '#components/conversation-own-message-band'
import { ConversationOwnMessageTicks } from '#components/conversation-own-message-ticks'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import type { useOwnMessageMove } from '#components/use-own-message-move'

// What is laid over the conversation to reach your own messages.
export function ConversationOwnMessageOverlays({
  scrollRef,
  bandHidden,
  viewProps: { isMobile = false, ownMessageSource: source, messages },
  move,
  moveDownToLatest,
}: {
  scrollRef: { current: HTMLDivElement | null }
  bandHidden: boolean
  viewProps: ConversationPaneViewProps
  move: ReturnType<typeof useOwnMessageMove>
  moveDownToLatest: (onTheWay: boolean) => boolean
}) {
  return (
    <>
      <ConversationOwnMessageBand
        scrollRef={scrollRef}
        hidden={bandHidden}
        source={source}
        move={move}
        moveDownToLatest={moveDownToLatest}
      />
      {source === undefined ? null : (
        <ConversationOwnMessageTicks
          key={source.sessionId}
          scrollRef={scrollRef}
          source={source}
          count={source.head + messages.length}
          move={move}
          isMobile={isMobile}
        />
      )}
    </>
  )
}
