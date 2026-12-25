import { parseCommandResult } from '#components/command-result-message'
import type { ChatItem } from '#types'

export type UserMessage = Extract<
  ChatItem,
  { type: 'user' | 'queued_user' | 'user_with_content' }
>

export function isSentByUser(message: UserMessage): boolean {
  return (
    message.type === 'queued_user' ||
    message.from == null ||
    message.from === ''
  )
}

// Sent, but not read by the agent yet.
export function isUnread(message: ChatItem) {
  return message.type === 'queued_user' && message.undelivered !== true
}

// Held by the server until the session is idle.
export function isWaitingForIdle(message: UserMessage): boolean {
  return (
    message.type === 'queued_user' &&
    message.whenIdle === true &&
    message.undelivered !== true
  )
}

// The server sends the result of a command as a message of the user.
export function userCommandResult(message: UserMessage) {
  // A held message is still what the user typed, whatever it looks like.
  if (!isSentByUser(message) || isWaitingForIdle(message)) return null
  if (message.type === 'user') return parseCommandResult(message.text)
  const texts = message.content.flatMap((part) =>
    part.type === 'text' ? [part.text] : [],
  )
  return texts.length === message.content.length
    ? parseCommandResult(texts.join('\n'))
    : null
}

export function isOwnMessage(message: ChatItem): message is UserMessage {
  return (
    (message.type === 'user' ||
      message.type === 'queued_user' ||
      message.type === 'user_with_content') &&
    isSentByUser(message) &&
    userCommandResult(message) === null
  )
}
