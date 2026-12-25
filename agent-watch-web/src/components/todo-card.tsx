import '#components/descendant-card-source.css'
import '#components/todo-card.css'

import { Button } from '@fohte/ui/button'
import { useContext, useId, useMemo, useState } from 'react'

import {
  AttachmentPreviewList,
  handleAttachmentPaste,
} from '#components/attachment-preview-list'
import { CollapsibleText } from '#components/collapsible-text'
import { ConversationParentLink } from '#components/conversation-parent-link'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { WithoutMarkdownCommands } from '#components/markdown-command-context'
import { MarkdownMessage } from '#components/markdown-message'
import { SettledCardContext } from '#components/settled-card-context'
import type { EncodedAttachment } from '#components/use-attachments'
import { useAttachments } from '#components/use-attachments'
import { cardDraftStorageKey, useDraft } from '#components/use-composer-draft'
import { closeCardKeyboard } from '#components/use-conversation-keyboard'
import { useFileDrop } from '#components/use-file-drop'
import { WithdrawnCard } from '#components/withdrawn-card'

type TodoCardProps = {
  seq?: number
  sessionId?: string
  isMobile?: boolean
  title: string
  detail: string | null
  imageSources?: Readonly<Record<string, string | null>>
  defaultDetailExpanded?: boolean
  resolution: 'completed' | 'rejected' | 'withdrawn' | null
  sessionEndedAt?: string
  now?: Date
  presentation?: 'conversation' | 'pending'
  defaultComment?: string
  onResolve: (
    resolution: 'completed' | 'rejected',
    comment: string | null,
    attachments?: readonly EncodedAttachment[],
  ) => Promise<boolean>
} & (
  | { sourceSession?: undefined; onSelectSession?: never }
  | {
      sourceSession: { id: string; title: string }
      onSelectSession: (id: string) => void
    }
)

type TodoCardHeadingProps = {
  isMobile: boolean
  status: string
} & (
  | { sourceSession?: undefined; onSelectSession?: never }
  | {
      sourceSession: { id: string; title: string }
      onSelectSession: (id: string) => void
    }
)

function TodoCardHeading(props: TodoCardHeadingProps) {
  if (props.sourceSession === undefined) {
    return <h2>{`To-do · ${props.status}`}</h2>
  }
  return (
    <h2 className="chat-todo-descendant-heading">
      <span>To-do · {props.status} ·</span>
      <span className="chat-descendant-source">
        <span>From</span>
        <ConversationParentLink
          parent={props.sourceSession}
          isMobile={props.isMobile}
          onSelectSession={props.onSelectSession}
          ariaLabel={`Open session: ${props.sourceSession.title}`}
        />
      </span>
    </h2>
  )
}

export function TodoCard({
  seq = 0,
  sessionId,
  sourceSession,
  onSelectSession,
  isMobile = false,
  title,
  detail,
  imageSources,
  defaultDetailExpanded = false,
  resolution,
  sessionEndedAt,
  now,
  presentation = 'conversation',
  defaultComment = '',
  onResolve,
}: TodoCardProps) {
  const isPending = presentation === 'pending'
  const [draftSessionId] = useState(() => sessionId ?? crypto.randomUUID())
  const conversationCardId = JSON.stringify([draftSessionId, 'todo', seq])
  const commentId = useId()
  const attachmentState = useAttachments(
    `${sessionId ?? 'todo'}:todo:${String(seq)}`,
  )
  const commentDraft = useDraft(
    cardDraftStorageKey('todo', draftSessionId, seq, 'comment'),
    defaultComment,
  )
  const { draft: comment, updateDraft, clearDraftIfUnchanged } = commentDraft
  const detailContent = useMemo(
    () =>
      detail === null ? null : (
        <MarkdownMessage
          todoSeq={seq}
          {...(imageSources === undefined ? {} : { imageSources })}
        >
          {detail}
        </MarkdownMessage>
      ),
    [detail, imageSources, seq],
  )
  const [detailExpanded, setDetailExpanded] = useState(defaultDetailExpanded)
  const [resolutionLocally, setResolutionLocally] = useState<
    'completed' | 'rejected' | null
  >(null)
  const [resolutionComment, setResolutionComment] = useState<string | null>(
    null,
  )
  const [isSubmitting, setIsSubmitting] = useState(false)
  const isSettled = useContext(SettledCardContext) !== null
  const canAttach = sessionEndedAt === undefined
  const { isFileDragActive, ...fileDropHandlers } = useFileDrop(
    attachmentState.onPasteFiles,
    canAttach && !isSubmitting,
    true,
  )
  if (resolution === 'withdrawn') {
    return (
      <WithdrawnCard
        kind="To-do"
        title={title}
        cardId={conversationCardId}
        {...(sessionEndedAt === undefined ? {} : { sessionEndedAt })}
        {...(now === undefined ? {} : { now })}
      />
    )
  }

  const currentResolution = resolution ?? resolutionLocally
  const isResolved = currentResolution !== null

  const resolveTodo = async (nextResolution: 'completed' | 'rejected') => {
    if (
      isResolved ||
      isSettled ||
      isSubmitting ||
      (canAttach &&
        (attachmentState.isProcessingAttachments ||
          attachmentState.hasLimitError))
    ) {
      return
    }
    closeCardKeyboard()
    const normalizedComment = comment.trim()
    const sentDraft = comment
    setIsSubmitting(true)
    try {
      const submit = async (attachments: readonly EncodedAttachment[]) => {
        const succeeded =
          attachments.length === 0
            ? await onResolve(
                nextResolution,
                normalizedComment === '' ? null : normalizedComment,
              )
            : await onResolve(
                nextResolution,
                normalizedComment === '' ? null : normalizedComment,
                attachments,
              )
        if (succeeded) {
          setResolutionLocally(nextResolution)
          setResolutionComment(normalizedComment)
          clearDraftIfUnchanged(sentDraft)
        }
        return succeeded
      }
      if (canAttach) {
        await attachmentState.sendWithAttachments(submit)
      } else {
        await submit([])
      }
    } finally {
      setIsSubmitting(false)
    }
  }

  if (isResolved) {
    const completionComment =
      resolution !== null
        ? defaultComment
        : (resolutionComment ?? comment.trim())
    const labels = {
      completed: ['done', 'Completed user task'],
      rejected: ['rejected', 'Rejected user task'],
    } as const
    const [status, ariaLabel] = labels[currentResolution]

    return (
      <article
        className="chat-todo-card"
        aria-label={ariaLabel}
        data-resolution={currentResolution}
        data-mobile={isMobile ? 'true' : undefined}
        data-conversation-card-id={conversationCardId}
      >
        <TodoCardHeading
          isMobile={isMobile}
          status={status}
          {...(sourceSession === undefined
            ? {}
            : { sourceSession, onSelectSession })}
        />
        <h3>
          <MarkdownMessage asTitle="link">{title}</MarkdownMessage>
        </h3>
        {completionComment !== '' ? (
          <WithoutMarkdownCommands>
            <MarkdownMessage
              className="chat-todo-completed-comment"
              {...(imageSources === undefined ? {} : { imageSources })}
            >
              {completionComment}
            </MarkdownMessage>
          </WithoutMarkdownCommands>
        ) : null}
        {resolution === null && canAttach ? (
          <AttachmentPreviewList attachments={attachmentState.attachments} />
        ) : null}
      </article>
    )
  }

  return (
    <article
      className={`chat-todo-card${isPending ? ' chat-todo-card--pending' : ''}`}
      aria-label="User task"
      aria-busy={
        isSubmitting || (canAttach && attachmentState.isProcessingAttachments)
      }
      data-resolution="pending"
      data-mobile={isMobile ? 'true' : undefined}
    >
      {isPending ? null : (
        <>
          <header className="chat-todo-heading">
            <TodoCardHeading
              isMobile={isMobile}
              status="pending"
              {...(sourceSession === undefined
                ? {}
                : { sourceSession, onSelectSession })}
            />
          </header>
          <h3>
            <MarkdownMessage asTitle="link">{title}</MarkdownMessage>
          </h3>
        </>
      )}
      {detailContent !== null ? (
        <CollapsibleText
          className="chat-todo-detail"
          expanded={detailExpanded}
          onExpandedChange={setDetailExpanded}
        >
          {detailContent}
        </CollapsibleText>
      ) : null}
      <label
        className={`chat-todo-comment-label${isPending ? ' pending-card-comment-label' : ''}`}
        htmlFor={commentId}
      >
        Comment (optional)
      </label>
      {!commentDraft.storageAvailable ? (
        <p className="conversation-error" role="status">
          Browser storage is unavailable. Drafts may not survive a page reload.
        </p>
      ) : null}
      <div className="chat-card-comment-drop-zone">
        {isFileDragActive ? (
          <FileDropIndicator label="Drop files to attach" variant="card" />
        ) : null}
        <textarea
          id={commentId}
          className="chat-todo-comment"
          rows={isPending && !isMobile && comment === '' ? 1 : 2}
          value={comment}
          {...(isPending ? { placeholder: 'Comment (optional)' } : {})}
          aria-label={isPending ? 'Comment (optional)' : undefined}
          disabled={isSubmitting}
          onPaste={
            canAttach
              ? (event) => {
                  handleAttachmentPaste(event, attachmentState.onPasteFiles)
                }
              : undefined
          }
          {...(canAttach ? fileDropHandlers : {})}
          onChange={(event) => {
            updateDraft(event.currentTarget.value)
          }}
        />
      </div>
      {canAttach ? (
        <AttachmentPreviewList
          attachments={attachmentState.attachments}
          {...(isSubmitting
            ? {}
            : { onRemove: attachmentState.removeAttachment })}
        />
      ) : null}
      {!canAttach || attachmentState.error === null ? null : (
        <p role="alert">{attachmentState.error}</p>
      )}
      <footer className="chat-todo-footer">
        <Button
          type="button"
          variant="plain"
          className="aw-button aw-button--primary"
          disabled={
            isSettled ||
            isSubmitting ||
            (canAttach &&
              (attachmentState.isProcessingAttachments ||
                attachmentState.hasLimitError))
          }
          onClick={() => {
            void resolveTodo('completed')
          }}
        >
          Mark done
        </Button>
        <Button
          type="button"
          variant="plain"
          className="aw-button chat-todo-reject"
          disabled={
            isSettled ||
            isSubmitting ||
            (canAttach &&
              (attachmentState.isProcessingAttachments ||
                attachmentState.hasLimitError))
          }
          onClick={() => {
            void resolveTodo('rejected')
          }}
        >
          Reject
        </Button>
      </footer>
    </article>
  )
}
