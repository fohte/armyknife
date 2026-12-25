import '#components/peer-message.css'

import { useContext, useEffect, useState } from 'react'

import { FileReferenceScope } from '#components/file-reference-scope'
import { ImageLightbox } from '#components/image-lightbox'
import { MarkdownMessage } from '#components/markdown-message'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { formatMessageTime } from '#components/message-time'
import { SessionLink } from '#components/session-link'
import { FileScopeContext } from '#referenced-files'
import type { ChatItem } from '#types'

type PeerMessageItem = Extract<ChatItem, { type: 'peer' }>

const tagOnlyLine = /^<\/?[A-Za-z_][A-Za-z0-9._:-]*(\s[^<>]*)?\/?>$/

function firstLine(content: PeerMessageItem['content']) {
  const line = content
    .flatMap((part) => (part.type === 'text' ? part.text.split('\n') : []))
    .map((text) => text.trim())
    .find((text) => text !== '' && !tagOnlyLine.test(text))
  return line?.replace(/^#{1,6}\s+/, '') ?? ''
}

export function PeerMessage({
  message,
  now,
  defaultOpen = false,
}: {
  message: PeerMessageItem
  now?: Date
  defaultOpen?: boolean
}) {
  const {
    isMobile = false,
    onSelectSession,
    requestReferences,
  } = useMarkdownSessionLinks()
  const fileScope = useContext(FileScopeContext)
  const [open, setOpen] = useState(defaultOpen)
  // armyknife's own notifications come from no session.
  const isArmyknife = message.session_id === 'unknown'
  useEffect(() => {
    if (!isArmyknife) requestReferences?.([message.session_id])
  }, [isArmyknife, message.session_id, requestReferences])
  const isSent = message.direction === 'to'
  const isFailed = message.failed === true
  const time = formatMessageTime(message.timestamp, now)

  const body = (
    <div className="chat-peer-content">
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
  )

  return (
    <article
      className={`chat-peer-message chat-peer-message-${message.direction}`}
      data-mobile={isMobile ? 'true' : undefined}
      data-failed={isFailed ? 'true' : undefined}
    >
      <div className="chat-peer-row">
        <span className="chat-peer-direction">
          <svg
            aria-hidden="true"
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <path d={isSent ? 'M7 17 17 7M8 7h9v9' : 'M17 7 7 17M16 17H7V8'} />
          </svg>
          {isSent ? 'To' : 'From'}
        </span>
        <div className="chat-peer-summary">
          <span className="chat-peer-partner">
            {isArmyknife ? (
              'armyknife'
            ) : (
              <SessionLink
                sessionId={message.session_id}
                titled
                fallbackTitle={message.session_title}
                onSelectSession={onSelectSession}
                sheet={isMobile}
              >
                {message.session_title ?? message.session_id}
              </SessionLink>
            )}
          </span>
          <MarkdownMessage asTitle="still" className="chat-peer-first">
            {firstLine(message.content)}
          </MarkdownMessage>
        </div>
        <button
          type="button"
          className="chat-peer-toggle"
          aria-expanded={open}
          aria-label={[
            'Show the full message',
            ...(isFailed ? ['Failed'] : []),
            ...(time === null ? [] : [time]),
          ].join(', ')}
          onClick={() => {
            setOpen(!open)
          }}
        >
          {isFailed && <span className="chat-peer-failed">Failed</span>}
          {time !== null && <time dateTime={message.timestamp}>{time}</time>}
          <span aria-hidden="true">{open ? '▾' : '▸'}</span>
        </button>
      </div>
      {/* A scope of its own, so that folding also drops an open excerpt. */}
      {!open ? null : fileScope === null ? (
        body
      ) : (
        <FileReferenceScope sessionId={fileScope.sessionId}>
          {body}
        </FileReferenceScope>
      )}
    </article>
  )
}
