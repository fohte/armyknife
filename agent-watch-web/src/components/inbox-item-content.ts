import type { CardType } from '#card-references'
import type { ChatItem, ConversationResponse, WaitingItem } from '#types'

type ImageSources = Readonly<Record<string, string | null>>

// What the item pane takes from the conversation of the item's session.
export type InboxItemContent = {
  card: { message: ChatItem; imageSources?: ImageSources } | null
  latestReply: {
    message: Extract<ChatItem, { type: 'assistant' }>
    imageSources?: ImageSources
  } | null
}

// The loaded message at `index`, with the images it refers to.
function withImages<Message extends ChatItem>(
  conversation: ConversationResponse,
  index: number,
  message: Message,
) {
  const imageSources =
    conversation.messageImageSources?.[String(conversation.start + index)]
  return { message, ...(imageSources === undefined ? {} : { imageSources }) }
}

export function cardTypeOf(kind: WaitingItem['kind']): CardType | null {
  return kind === 'Proposal' ? 'proposal' : kind === 'Todo' ? 'todo' : null
}

function findCard(
  conversation: ConversationResponse,
  { kind, seq, requestId }: WaitingItem,
): InboxItemContent['card'] {
  const cardType = cardTypeOf(kind)
  if (cardType !== null) {
    const card = conversation.pendingDescendantCards?.find(
      ({ own, item }) =>
        own === true && item.type === cardType && item.seq === seq,
    )
    return card === undefined
      ? null
      : {
          message: card.item,
          ...(card.imageSources === undefined
            ? {}
            : { imageSources: card.imageSources }),
        }
  }
  const type =
    kind === 'Question'
      ? 'question'
      : kind === 'Approve' || kind === 'Plan'
        ? 'permission'
        : null
  // A question can wait without a permission request, and then has no ID.
  if (type === null || (requestId === undefined && type !== 'question')) {
    return null
  }
  const index = conversation.messages.findLastIndex(
    (message) =>
      message.type === type &&
      (requestId === undefined || message.requestId === requestId),
  )
  const message = conversation.messages[index]
  if (
    message === undefined ||
    (requestId === undefined &&
      message.type === 'question' &&
      (message.cancelled === true ||
        message.questions.some((question) => question.answer !== null)))
  ) {
    return null
  }
  return withImages(conversation, index, message)
}

export function findInboxItemContent(
  conversation: ConversationResponse,
  waiting: WaitingItem,
): InboxItemContent {
  const index = conversation.messages.findLastIndex(
    (message) => message.type === 'assistant',
  )
  const reply = conversation.messages[index]
  return {
    card: findCard(conversation, waiting),
    latestReply:
      reply?.type === 'assistant'
        ? withImages(conversation, index, reply)
        : null,
  }
}
