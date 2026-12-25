import type { ChatItem } from '#types'

type UserMessage = Extract<
  ChatItem,
  { type: 'user' | 'queued_user' | 'user_with_content' }
>

export function ownMessageFirstLine(message: UserMessage): string {
  const content =
    message.type === 'user'
      ? [{ type: 'text' as const, text: message.text }]
      : message.content
  const lines = content
    .flatMap((part) => (part.type === 'text' ? part.text.split('\n') : []))
    .map((text) => text.trim())
    .filter((text) => text !== '')
  // A reply to a selection starts with the quote of what it answers.
  const line = lines.find((text) => !text.startsWith('>')) ?? lines[0]
  if (line !== undefined) return line
  return content.some((part) => part.type === 'image') ? 'Image' : 'File'
}
