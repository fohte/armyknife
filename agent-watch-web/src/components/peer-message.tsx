import '#components/peer-message.css'

import type { SyntheticEvent } from 'react'

import { ImageLightbox } from '#components/image-lightbox'
import { MarkdownMessage } from '#components/markdown-message'
import { useCurrentSessionLinkTarget } from '#components/markdown-session-links'
import { formatMessageTime } from '#components/message-time'
import { SessionLink } from '#components/session-link'
import type { ChatItem } from '#types'

type PeerMessageItem = Extract<ChatItem, { type: 'peer' }>

// A sheet or hover card opened from the message is portaled elsewhere, yet React
// still bubbles its events to the message.
function belongsToAnotherControl({ target, currentTarget }: SyntheticEvent) {
  return (
    target instanceof Element &&
    (!currentTarget.contains(target) || target.closest('a, button') !== null)
  )
}

export function PeerMessage({
  message,
  onSelectSession,
  now,
}: {
  message: PeerMessageItem
  onSelectSession: (id: string) => void
  now?: Date
}) {
  const currentTarget = useCurrentSessionLinkTarget(message.session_id)
  const foundTarget = currentTarget
  const sessionName =
    foundTarget?.title ??
    (message.session_id === 'unknown'
      ? 'armyknife'
      : `${message.session_title ?? message.session_id} (ended)`)
  const directionLabel = message.direction === 'from' ? 'FROM' : 'TO'
  const isFailed = message.failed === true
  const time = formatMessageTime(message.timestamp, now)
  const openSession = () => {
    if (foundTarget === undefined) return
    onSelectSession(message.session_id)
  }

  return (
    <article
      className={`chat-peer-message chat-peer-message-${message.direction}`}
      data-failed={isFailed ? 'true' : undefined}
    >
      <div className="chat-peer-label">
        <span>{directionLabel}</span>
        {message.direction === 'to' && (
          <span className="chat-peer-status">
            {isFailed ? 'FAILED' : 'SENT'}
          </span>
        )}
        {foundTarget === undefined ? (
          <span className="chat-peer-session-name" title={sessionName}>
            {sessionName}
          </span>
        ) : (
          <SessionLink
            session={foundTarget}
            onSelectSession={onSelectSession}
            title={sessionName}
          >
            {sessionName}
          </SessionLink>
        )}
        {time !== null && <time dateTime={message.timestamp}>{time}</time>}
      </div>
      <div
        className={`chat-peer-content${foundTarget === undefined ? ' chat-peer-content-unavailable' : ''}`}
        role={foundTarget === undefined ? undefined : 'link'}
        tabIndex={foundTarget === undefined ? undefined : 0}
        aria-label={
          foundTarget === undefined ? undefined : `Open ${sessionName}`
        }
        onClick={(event) => {
          if (!belongsToAnotherControl(event)) openSession()
        }}
        onKeyDown={(event) => {
          if (belongsToAnotherControl(event)) return
          if (event.key === 'Enter' || event.key === ' ') {
            event.preventDefault()
            openSession()
          }
        }}
      >
        {message.content.map((part, index) =>
          part.type === 'text' ? (
            <MarkdownMessage
              className="chat-peer-text"
              key={`text-${String(index)}`}
            >
              {part.text}
            </MarkdownMessage>
          ) : part.type === 'image' && part.available ? (
            <ImageLightbox
              key={`image-${String(index)}`}
              src={part.source}
              alt="Attached image"
              loading="lazy"
              decoding="async"
              imageClassName="chat-peer-image"
            />
          ) : part.type === 'image' ? (
            <p
              className="chat-peer-image-unavailable"
              key={`image-${String(index)}`}
            >
              画像はもうありません
            </p>
          ) : (
            <p className="chat-peer-file" key={`file-${String(index)}`}>
              {part.name}
            </p>
          ),
        )}
      </div>
    </article>
  )
}
