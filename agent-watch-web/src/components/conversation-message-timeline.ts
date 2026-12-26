import type { ChatItem, Session } from '#types'

function isVisibleConversationMessage(
  message: ChatItem,
  sessionCategory: Session['category'],
  isCompacting: boolean,
): boolean {
  return (
    message.type !== 'tool_in_progress' ||
    // A rest is already a row of the tool calls before it.
    (message.rest === undefined &&
      sessionCategory !== 'in_progress' &&
      !isCompacting)
  )
}

export function getVisibleConversationMessageEntries(
  messages: readonly ChatItem[],
  sessionCategory: Session['category'],
  isCompacting: boolean,
): { message: ChatItem; index: number }[] {
  return messages.flatMap((message, index) =>
    isVisibleConversationMessage(message, sessionCategory, isCompacting)
      ? [{ message, index }]
      : [],
  )
}

export function parseMessageTimestamp(timestamp?: string): number | undefined {
  const time = Date.parse(timestamp ?? '')
  return Number.isNaN(time) ? undefined : time
}
