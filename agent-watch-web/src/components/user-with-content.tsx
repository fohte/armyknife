import '#components/user-with-content.css'

import { type ReactNode, useEffect, useState } from 'react'

import { CommandResult } from '#components/command-result'
import { parseCommandResult } from '#components/command-result-message'
import { FoldedUserText } from '#components/folded-user-text'
import { ImageLightbox } from '#components/image-lightbox'
import { MarkdownMessage } from '#components/markdown-message'
import { MessageActions } from '#components/message-actions'
import { formatMessageTime } from '#components/message-time'
import { ownMessageFirstLine } from '#components/own-message-first-line'
import type { HeldPromptProps } from '#components/use-held-prompt-actions'
import type { ChatItem, RewindMode, Session, UserContentPart } from '#types'

type UserMessage = Extract<
  ChatItem,
  { type: 'user' | 'queued_user' | 'user_with_content' }
>

type UndeliveredMessageState =
  'no' | 'resend' | 'resumeResend' | 'resending' | 'grouped'

export type UndeliveredMessageProps = {
  state?: UndeliveredMessageState
  count?: number
  pending?: boolean
  actionsReady?: boolean
  canResume?: boolean
  error?: string
  messageIds?: readonly string[]
  onResend?: (messageIds: readonly string[], resume: boolean) => void
  onDiscard?: (messageIds: readonly string[]) => void
}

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

function UserParts({
  framed,
  children,
}: {
  framed: boolean
  children: ReactNode
}) {
  return framed ? <div className="chat-user-frame">{children}</div> : children
}

export function UserWithContent({
  message,
  now,
  sessionId,
  canRewind,
  sessionEngine,
  onRewind = () => Promise.resolve(false),
  rewindMenuOpen = false,
  navigationHighlighted = false,
  commandOutputHighlighted = false,
  messageActionsOpen = false,
  messageActionsIndex,
  onMobileMessageTap,
  conversationIndex,
  undelivered,
  isMobile = false,
  held,
}: {
  message: UserMessage
  sessionId?: string | undefined
  now?: Date
  canRewind?: boolean
  sessionEngine?: Session['engine']
  onRewind?: (
    messageId: string,
    mode: RewindMode,
    draft: string,
    messageTimestamp?: string,
  ) => Promise<boolean>
  rewindMenuOpen?: boolean
  navigationHighlighted?: boolean
  commandOutputHighlighted?: boolean
  messageActionsOpen?: boolean
  messageActionsIndex?: number
  onMobileMessageTap?: (index: number | null) => void
  conversationIndex?: number
  undelivered?: UndeliveredMessageProps
  isMobile?: boolean
  held?: HeldPromptProps
}) {
  const undeliveredState = undelivered?.state ?? 'no'
  const undeliveredCount = undelivered?.count ?? 1
  const undeliveredPending = undelivered?.pending ?? false
  const undeliveredActionsReady = undelivered?.actionsReady ?? true
  const undeliveredCanResume = undelivered?.canResume ?? true
  const undeliveredError = undelivered?.error
  const undeliveredMessageIds = undelivered?.messageIds ?? []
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
  const queued = message.type === 'queued_user'
  // Held by the server until the session is idle.
  const waits =
    message.type === 'queued_user' &&
    message.whenIdle === true &&
    message.undelivered !== true
  const isOwnMessage = queued || message.from == null || message.from === ''
  // The server sends the result of a command as a message of the user.
  const commandResult =
    isOwnMessage && !waits && content.every((part) => part.type === 'text')
      ? parseCommandResult(draftText)
      : null
  // Sent, but not read by the agent yet.
  const unread = queued && message.undelivered !== true
  const time = formatMessageTime(message.timestamp, now)
  const label = waits
    ? 'You · Sends when idle'
    : queued
      ? unread
        ? 'You · Queued'
        : 'You'
      : message.from != null && message.from !== ''
        ? `From ${message.from}`
        : 'You'
  const messageId = 'id' in message ? message.id : undefined
  // The id of a queued prompt stays when the message is delivered.
  const textId = message.queuedPromptId ?? messageId
  const rewindId =
    message.type === 'user' || message.type === 'user_with_content'
      ? message.rewindId
      : undefined
  return (
    <article
      className={
        commandResult === null
          ? 'chat-user-group'
          : 'chat-user-group chat-command-result'
      }
      data-conversation-index={conversationIndex}
      data-message-id={messageId}
      data-command-result={commandResult === null ? undefined : 'true'}
      data-command-output-highlighted={
        commandOutputHighlighted ? 'true' : undefined
      }
      data-own-message={
        isOwnMessage && commandResult === null ? 'true' : undefined
      }
      data-own-message-first-line={
        isOwnMessage && commandResult === null
          ? ownMessageFirstLine(message)
          : undefined
      }
      data-own-message-highlighted={navigationHighlighted ? 'true' : undefined}
      data-undelivered={
        undeliveredState !== 'no' ? undeliveredState : undefined
      }
      data-undelivered-only-discard={
        undeliveredState === 'resumeResend' && !undeliveredCanResume
          ? 'true'
          : undefined
      }
      data-mobile={isMobile ? 'true' : undefined}
      aria-label={
        undeliveredState === 'no'
          ? undefined
          : commandResult === null
            ? 'Your message, not delivered'
            : 'Command result, not delivered'
      }
    >
      {commandResult === null ? (
        <div className="chat-from">
          {label}
          {waits && held !== undefined ? (
            <span className="chat-held-actions">
              <button
                type="button"
                disabled={held.busy}
                onClick={held.onSendNow}
              >
                Send now
              </button>
              <button
                className="chat-held-cancel"
                type="button"
                disabled={held.busy}
                onClick={held.onCancel}
              >
                Cancel
              </button>
            </span>
          ) : null}
          {time !== null && !unread && (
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
                        message.timestamp,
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
                          message.timestamp,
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
                          message.timestamp,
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
                          message.timestamp,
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
      ) : null}
      <MessageActions
        isMobile={isMobile}
        messageId={message.type === 'queued_user' ? undefined : message.id}
        sessionId={sessionId}
        text={draftText}
        menuOpen={messageActionsOpen}
        messageActionsIndex={messageActionsIndex}
        {...(onMobileMessageTap === undefined ? {} : { onMobileMessageTap })}
      >
        {commandResult === null ? (
          <UserParts framed={unread}>
            {content.map((part, partIndex) =>
              part.type === 'text' ? (
                isOwnMessage ? (
                  <FoldedUserText
                    key={`text-${String(partIndex)}`}
                    storageKey={
                      textId === undefined
                        ? undefined
                        : JSON.stringify([sessionId, textId, partIndex])
                    }
                  >
                    <MarkdownMessage className="chat-user-message">
                      {part.text}
                    </MarkdownMessage>
                  </FoldedUserText>
                ) : (
                  <MarkdownMessage
                    className="chat-user-message"
                    key={`text-${String(partIndex)}`}
                  >
                    {part.text}
                  </MarkdownMessage>
                )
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
          </UserParts>
        ) : (
          <CommandResult
            result={commandResult}
            isMobile={isMobile}
            {...(unread
              ? { time: 'Queued' }
              : time === null
                ? {}
                : { time, dateTime: message.timestamp })}
          />
        )}
      </MessageActions>
      {undeliveredState !== 'no' && undeliveredState !== 'grouped' ? (
        <div className="chat-undelivered-band">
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
            <div className="chat-undelivered-description-copy">
              <div>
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
              </div>
              {undeliveredError === undefined ? null : (
                <p className="chat-undelivered-error" role="alert">
                  {undeliveredError}
                </p>
              )}
            </div>
          </div>
          {undeliveredMessageIds.length === 0 ||
          undeliveredState === 'resending' ? null : (
            <div className="chat-undelivered-actions">
              {undeliveredState !== 'resumeResend' || undeliveredCanResume ? (
                <button
                  className="chat-undelivered-primary"
                  type="button"
                  aria-label={`${undeliveredState === 'resumeResend' ? 'Resume and resend' : 'Resend'} ${String(undeliveredCount)} ${undeliveredCount === 1 ? 'message' : 'messages'}`}
                  disabled={undeliveredPending || !undeliveredActionsReady}
                  onClick={() =>
                    undelivered?.onResend?.(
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
                aria-label={`Discard ${String(undeliveredCount)} ${undeliveredCount === 1 ? 'message' : 'messages'}`}
                disabled={undeliveredPending || !undeliveredActionsReady}
                onClick={() => undelivered?.onDiscard?.(undeliveredMessageIds)}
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
