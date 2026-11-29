import '#components/user-with-content.css'

import { useEffect, useState } from 'react'

import { isCommandResultText } from '#components/command-result-message'
import { ImageLightbox } from '#components/image-lightbox'
import { MarkdownMessage } from '#components/markdown-message'
import { MessageActions } from '#components/message-actions'
import { formatMessageTime } from '#components/message-time'
import type { ChatItem, RewindMode, Session, UserContentPart } from '#types'

type UserMessage = Extract<
  ChatItem,
  { type: 'user' | 'queued_user' | 'user_with_content' }
>

function UserImage({
  source,
  available,
}: {
  source: string
  available: boolean
}) {
  const [isAvailable, setIsAvailable] = useState(available)

  useEffect(() => {
    setIsAvailable(available)
  }, [available, source])

  if (!isAvailable) {
    return <p className="chat-image-unavailable">画像はもうありません</p>
  }

  return (
    <ImageLightbox
      src={source}
      alt="Attached image"
      loading="lazy"
      decoding="async"
      imageClassName="chat-user-image"
      onError={() => {
        setIsAvailable(false)
      }}
    />
  )
}

export function UserWithContent({
  message,
  isMobile = false,
  sessionId,
  now,
  canRewind,
  sessionEngine,
  onRewind = () => Promise.resolve(false),
  rewindMenuOpen = false,
  navigationHighlighted = false,
  commandOutputHighlighted = false,
  messageActionsOpen = false,
  conversationIndex,
}: {
  message: UserMessage
  isMobile?: boolean
  sessionId?: string | undefined
  now?: Date
  canRewind?: boolean
  sessionEngine?: Session['engine']
  onRewind?: (
    messageId: string,
    mode: RewindMode,
    draft: string,
    timelineIndex?: number,
  ) => Promise<boolean>
  rewindMenuOpen?: boolean
  navigationHighlighted?: boolean
  commandOutputHighlighted?: boolean
  messageActionsOpen?: boolean
  conversationIndex?: number
}) {
  const content: UserContentPart[] =
    message.type === 'user'
      ? [{ type: 'text', text: message.text }]
      : message.content
  const draftText = content
    .filter(
      (part): part is Extract<UserContentPart, { type: 'text' }> =>
        part.type === 'text',
    )
    .map((part) => part.text)
    .join('\n')
  const isCommandResultMessage = isCommandResultText(draftText)
  const queued = message.type === 'queued_user'
  const isOwnMessage = queued || message.from == null || message.from === ''
  const time = formatMessageTime(message.timestamp, now)
  const label = queued
    ? 'You · Queued'
    : message.from != null && message.from !== ''
      ? `From ${message.from}`
      : 'You'
  const rewindId =
    message.type === 'user' || message.type === 'user_with_content'
      ? message.rewindId
      : undefined
  return (
    <article
      className="chat-user-group"
      data-conversation-index={conversationIndex}
      data-message-id={'id' in message ? message.id : undefined}
      data-command-result={isCommandResultMessage ? 'true' : undefined}
      data-command-output-highlighted={
        commandOutputHighlighted ? 'true' : undefined
      }
      data-own-message={isOwnMessage ? 'true' : undefined}
      data-own-message-highlighted={navigationHighlighted ? 'true' : undefined}
    >
      <div className="chat-from">
        {label}
        {time !== null && (
          <>
            {' · '}
            <time dateTime={message.timestamp}>{time}</time>
          </>
        )}
        {canRewind === true && rewindId !== undefined ? (
          <details className="chat-rewind-menu" open={rewindMenuOpen}>
            <summary>Rewind</summary>
            <div
              className="chat-rewind-menu-options"
              role="group"
              aria-label="Rewind options"
            >
              {sessionEngine === 'codex' ? (
                <button
                  type="button"
                  onClick={() => {
                    void onRewind(
                      rewindId,
                      'conversation',
                      draftText,
                      conversationIndex,
                    )
                  }}
                >
                  Conversation only
                </button>
              ) : (
                <>
                  <button
                    type="button"
                    onClick={() => {
                      void onRewind(
                        rewindId,
                        'conversation_and_code',
                        draftText,
                        conversationIndex,
                      )
                    }}
                  >
                    Conversation and code
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      void onRewind(
                        rewindId,
                        'conversation',
                        draftText,
                        conversationIndex,
                      )
                    }}
                  >
                    Conversation only
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      void onRewind(
                        rewindId,
                        'code',
                        draftText,
                        conversationIndex,
                      )
                    }}
                  >
                    Code only
                  </button>
                </>
              )}
            </div>
          </details>
        ) : null}
      </div>
      <MessageActions
        isMobile={isMobile}
        messageId={message.type === 'queued_user' ? undefined : message.id}
        sessionId={sessionId}
        text={draftText}
        menuOpen={messageActionsOpen}
      >
        {content.map((part, partIndex) =>
          part.type === 'text' ? (
            <MarkdownMessage
              className="chat-user-message"
              key={`text-${String(partIndex)}`}
            >
              {part.text}
            </MarkdownMessage>
          ) : part.type === 'image' ? (
            <UserImage
              key={`image-${String(partIndex)}`}
              source={part.source}
              available={part.available}
            />
          ) : (
            <p className="chat-user-file" key={`file-${String(partIndex)}`}>
              {part.name}
            </p>
          ),
        )}
      </MessageActions>
    </article>
  )
}
