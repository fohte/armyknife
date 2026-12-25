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
  const line = content
    .flatMap((part) => (part.type === 'text' ? part.text.split('\n') : []))
    .map((text) => text.trim())
    .find((text) => text !== '')
  if (line !== undefined) return line
  return content.some((part) => part.type === 'image') ? 'Image' : 'File'
}
