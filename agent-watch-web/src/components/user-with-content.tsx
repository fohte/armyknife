import '#components/user-with-content.css'

import { useEffect, useState } from 'react'

import { isCommandResultText } from '#components/command-result-message'
import { ImageLightbox } from '#components/image-lightbox'
import { MarkdownMessage } from '#components/markdown-message'
import { formatMessageTime } from '#components/message-time'
import type { ChatItem, RewindMode, Session, UserContentPart } from '#types'

type UserMessage = Extract<
  ChatItem,
  { type: 'user' | 'queued_user' | 'user_with_content' }
>

export type UndeliveredMessageState =
  'no' | 'resend' | 'resumeResend' | 'resending' | 'grouped'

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
  now,
  canRewind,
  sessionEngine,
  onRewind = () => Promise.resolve(false),
  rewindMenuOpen = false,
  navigationHighlighted = false,
  commandOutputHighlighted = false,
  conversationIndex,
  undeliveredState = 'no',
  undeliveredCount = 1,
  undeliveredPending = false,
  undeliveredActionsReady = true,
  undeliveredCanResume = true,
  undeliveredError,
  undeliveredMessageIds = [],
  onUndeliveredResend,
  onUndeliveredDiscard,
  isMobile = false,
}: {
  message: UserMessage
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
  conversationIndex?: number
  undeliveredState?: UndeliveredMessageState
  undeliveredCount?: number
  undeliveredPending?: boolean
  undeliveredActionsReady?: boolean
  undeliveredCanResume?: boolean
  undeliveredError?: string
  undeliveredMessageIds?: readonly string[]
  onUndeliveredResend?: (messageIds: readonly string[], resume: boolean) => void
  onUndeliveredDiscard?: (messageIds: readonly string[]) => void
  isMobile?: boolean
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
    ? message.undelivered === true
      ? 'You'
      : 'You · Queued'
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
      data-command-result={isCommandResultMessage ? 'true' : undefined}
      data-command-output-highlighted={
        commandOutputHighlighted ? 'true' : undefined
      }
      data-own-message={isOwnMessage ? 'true' : undefined}
      data-own-message-highlighted={navigationHighlighted ? 'true' : undefined}
      data-undelivered={
        undeliveredState !== 'no' ? undeliveredState : undefined
      }
      data-mobile={isMobile ? 'true' : undefined}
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
      {undeliveredState !== 'no' && undeliveredState !== 'grouped' ? (
        <div className="chat-undelivered-band" role="status">
          <div className="chat-undelivered-description">
            <span className="chat-undelivered-icon" aria-hidden="true">
              {undeliveredState === 'resending' ? (
                <svg viewBox="0 0 24 24" fill="none">
                  <path d="M21 12a9 9 0 1 1-6.2-8.6" />
                </svg>
              ) : (
                <svg viewBox="0 0 24 24" fill="none">
                  <circle cx="12" cy="12" r="10" />
                  <path d="M12 8v4m0 4h.01" />
                </svg>
              )}
            </span>
            <span>
              <strong>
                {undeliveredState === 'resending'
                  ? 'Resending…'
                  : undeliveredCount > 1
                    ? `${String(undeliveredCount)} messages were not delivered.`
                    : 'Not delivered.'}
              </strong>{' '}
              {undeliveredState === 'resending'
                ? 'It is sent once the session is running.'
                : `The session exited before it read ${undeliveredCount > 1 ? 'them.' : 'this message.'}`}
            </span>
          </div>
          {undeliveredError === undefined ? null : (
            <p className="chat-undelivered-error">{undeliveredError}</p>
          )}
          {undeliveredMessageIds.length === 0 ||
          undeliveredState === 'resending' ? null : (
            <div className="chat-undelivered-actions">
              {undeliveredState !== 'resumeResend' || undeliveredCanResume ? (
                <button
                  className="chat-undelivered-primary"
                  type="button"
                  disabled={undeliveredPending || !undeliveredActionsReady}
                  onClick={() =>
                    onUndeliveredResend?.(
                      undeliveredMessageIds,
                      undeliveredState === 'resumeResend',
                    )
                  }
                >
                  {undeliveredState === 'resumeResend'
                    ? 'Resume and resend'
                    : 'Resend'}
                  {undeliveredCount > 1 ? ` ${String(undeliveredCount)}` : ''}
                </button>
              ) : null}
              <button
                className="chat-undelivered-discard"
                type="button"
                disabled={undeliveredPending || !undeliveredActionsReady}
                onClick={() => onUndeliveredDiscard?.(undeliveredMessageIds)}
              >
                Discard
                {undeliveredCount > 1 ? ` ${String(undeliveredCount)}` : ''}
              </button>
            </div>
          )}
        </div>
      ) : null}
    </article>
  )
}
