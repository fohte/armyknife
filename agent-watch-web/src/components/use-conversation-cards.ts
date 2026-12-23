import {
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'

import {
  cardKey,
  cardMessageId,
  type CardType,
  parseCardMessageId,
} from '#card-references'
import {
  itemKey,
  listedCards,
  pendingCardKey,
} from '#components/pending-cards-model'
import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'
import { ReferencedItemsContext } from '#referenced-items'
import type { SessionOperation } from '#session-operations'
import type { PendingCard } from '#types'

type UseConversationCardsOptions = {
  sessionId: string
  // The server's list, which an answer still being sent does not change.
  loadedCards: readonly PendingCard[] | undefined
  displayedCards: readonly PendingCard[] | undefined
  // The operations that are still being sent.
  operations: readonly { operation: SessionOperation }[]
  linkedMessage: LinkedConversationMessage | null
  // Whether what the linked message points at has been fetched.
  linkedMessageSettled: boolean
  onSelectMessage: ((sessionId: string, messageId: string) => void) | undefined
}

// Connects the links to proposals and to-dos with the cards of a conversation.
export function useConversationCards({
  sessionId,
  loadedCards,
  displayedCards,
  operations,
  linkedMessage,
  linkedMessageSettled,
  onSelectMessage,
}: UseConversationCardsOptions) {
  const items = useContext(ReferencedItemsContext)
  const [requestedCardKey, setRequestedCardKey] = useState<string | null>(null)
  const pendingCardOperationKeys = useMemo(
    () =>
      operations.flatMap(({ operation }) => {
        if (operation.type === 'proposal_answer') {
          return [
            pendingCardKey(operation.sessionId, 'proposal', operation.seq),
          ]
        }
        if (operation.type === 'todo_resolve') {
          return [pendingCardKey(operation.sessionId, 'todo', operation.seq)]
        }
        return []
      }),
    [operations],
  )

  // A card that joins or leaves the list has been registered, answered, or
  // withdrawn, so its links are looked up again. The server leaves out an empty
  // list.
  const previousKeys = useRef<ReadonlySet<string>>(new Set())
  useEffect(() => {
    const keys = new Set(
      loadedCards?.map((card) =>
        cardKey(card.sessionId, card.item.type, card.item.seq),
      ),
    )
    const previous = previousKeys.current
    previousKeys.current = keys
    items?.cards.refresh([
      ...Array.from(keys).filter((key) => !previous.has(key)),
      ...Array.from(previous).filter((key) => !keys.has(key)),
    ])
  }, [items, loadedCards])

  // Asks the pending list to show the card, if it lists it.
  const showInPendingList = (
    cardSessionId: string,
    type: CardType,
    seq: number,
  ) => {
    const card = listedCards(
      displayedCards ?? [],
      pendingCardOperationKeys,
    ).find(
      ({ sessionId: listedSessionId, item }) =>
        listedSessionId === cardSessionId &&
        item.type === type &&
        item.seq === seq,
    )
    if (card === undefined) return false
    setRequestedCardKey(itemKey(card))
    return true
  }
  const showInPendingListRef = useRef(showInPendingList)
  showInPendingListRef.current = showInPendingList

  // A link that led here may point at a card that still waits, which the list
  // holds instead of the conversation.
  const handledRequest = useRef<string | null>(null)
  useEffect(() => {
    if (linkedMessage === null || !linkedMessageSettled) return
    const card = parseCardMessageId(linkedMessage.id)
    const request = `${linkedMessage.id}:${String(linkedMessage.requestId ?? 0)}`
    if (card === null || handledRequest.current === request) return
    handledRequest.current = request
    showInPendingListRef.current(sessionId, card.type, card.seq)
  }, [linkedMessage, linkedMessageSettled, sessionId])

  const onRequestedCardKeyHandled = useCallback(() => {
    setRequestedCardKey(null)
  }, [])

  return {
    viewProps: {
      pendingCardOperationKeys,
      requestedCardKey,
      onRequestedCardKeyHandled,
    },
    selectCard: (cardSessionId: string, type: CardType, seq: number) => {
      if (showInPendingList(cardSessionId, type, seq)) return
      onSelectMessage?.(cardSessionId, cardMessageId(type, seq))
    },
  }
}
