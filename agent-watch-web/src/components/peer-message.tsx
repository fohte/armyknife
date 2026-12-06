import '#components/peer-message.css'

import { ImageLightbox } from '#components/image-lightbox'
import { MarkdownMessage } from '#components/markdown-message'
import { useCurrentSessionLinkTarget } from '#components/markdown-session-links'
import { formatMessageTime } from '#components/message-time'
import { SessionLink } from '#components/session-link'
import type { ChatItem, SessionLinkTarget } from '#types'

type PeerMessageItem = Extract<ChatItem, { type: 'peer' }>

export function PeerMessage({
  message,
  onSelectSession,
  sessions,
  now,
}: {
  message: PeerMessageItem
  onSelectSession: (id: string) => void
  sessions?: readonly SessionLinkTarget[]
  now?: Date
}) {
  const currentTarget = useCurrentSessionLinkTarget(message.session_id)
  const foundTarget =
    currentTarget ??
    sessions?.find((session) => session.id === message.session_id)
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
          if (
            event.target instanceof Element &&
            event.target.closest('a, button') !== null
          ) {
            return
          }
          openSession()
        }}
        onKeyDown={(event) => {
          if (
            event.target instanceof Element &&
            event.target.closest('a, button') !== null
          ) {
            return
          }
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
