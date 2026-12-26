import '#components/todo-record.css'

import { Check, File as FileIcon, X } from 'lucide-react'
import { useEffect } from 'react'

import { FoldedUserText } from '#components/folded-user-text'
import { ItemLink } from '#components/item-link'
import { MarkdownMessage } from '#components/markdown-message'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { formatMessageTime } from '#components/message-time'
import { ReferenceTitle } from '#components/reference-title'
import { splitCommentImages } from '#components/todo-record-comment'
import type { TodoResolutionRecord } from '#types'

const RESOLUTIONS = {
  completed: { Icon: Check, word: 'Done' },
  rejected: { Icon: X, word: 'Rejected' },
}

/** The user's answer to a to-do, at the time of the action. */
export function TodoRecord({
  todo: { seq, title, resolution, comment },
  files = [],
  timestamp,
  sessionId,
  imageSources,
  isMobile = false,
  now,
}: {
  todo: TodoResolutionRecord
  files?: readonly string[] | undefined
  timestamp?: string | undefined
  sessionId?: string | undefined
  imageSources?: Readonly<Record<string, string | null>> | undefined
  isMobile?: boolean
  now?: Date | undefined
}) {
  const { Icon, word } = RESOLUTIONS[resolution]
  const reference = `todo-${String(seq)}`
  const time = formatMessageTime(timestamp, now)
  const { text, images } = splitCommentImages(comment ?? '')
  const sources = imageSources === undefined ? {} : { imageSources }
  // The strip is not Markdown, so nothing else looks the to-do up.
  const { requestItems } = useMarkdownSessionLinks()
  useEffect(() => {
    requestItems?.(reference, sessionId ?? null)
  }, [reference, sessionId, requestItems])
  const link = (
    <>
      <span className="chat-todo-record-reference">{reference}</span>{' '}
      <ReferenceTitle writerId={sessionId}>{title}</ReferenceTitle>
    </>
  )

  return (
    <article
      className="chat-todo-record"
      data-resolution={resolution}
      data-mobile={isMobile ? 'true' : undefined}
    >
      <div className="chat-todo-record-strip">
        <Icon aria-hidden="true" size={13} strokeWidth={2.5} />
        <div className="chat-todo-record-subject">
          <span className="chat-todo-record-word">{word}</span>{' '}
          <span className="chat-todo-record-title">
            {sessionId === undefined ? (
              link
            ) : (
              <ItemLink
                reference={{
                  kind: 'card',
                  text: reference,
                  sessionId,
                  type: 'todo',
                  seq,
                }}
                display="written"
                sheet={isMobile}
              >
                {link}
              </ItemLink>
            )}
          </span>
        </div>
        {time === null ? null : <time dateTime={timestamp}>{time}</time>}
      </div>
      {text === '' && images === '' && files.length === 0 ? null : (
        <div className="chat-todo-record-body">
          {text === '' ? null : (
            <FoldedUserText
              storageKey={JSON.stringify([sessionId, 'todo-record', seq])}
            >
              <MarkdownMessage className="chat-user-message" {...sources}>
                {text}
              </MarkdownMessage>
            </FoldedUserText>
          )}
          {images === '' ? null : (
            <div className="chat-todo-record-images">
              <MarkdownMessage {...sources}>{images}</MarkdownMessage>
            </div>
          )}
          {files.length === 0 ? null : (
            <ul className="chat-todo-record-files">
              {files.map((name, index) => (
                <li key={`${String(index)}-${name}`}>
                  <FileIcon aria-hidden="true" size={14} />
                  <span>{name}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </article>
  )
}
