import '#components/card-comment.css'
import '#components/descendant-card-source.css'
import '#components/proposal-card.css'

import { Button } from '@fohte/ui/button'
import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react'

import {
  AttachmentPreviewList,
  handleAttachmentPaste,
} from '#components/attachment-preview-list'
import { belongsToAnotherControl } from '#components/belongs-to-another-control'
import { numberShortcutChoice } from '#components/conversation-keyboard'
import { ConversationParentLink } from '#components/conversation-parent-link'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { WithoutMarkdownCommands } from '#components/markdown-command-context'
import { MarkdownMessage } from '#components/markdown-message'
import { useSessionConversationKeyboardActive } from '#components/session-conversation-keyboard-context'
import { SettledCardContext } from '#components/settled-card-context'
import type { EncodedAttachment } from '#components/use-attachments'
import { useAttachments } from '#components/use-attachments'
import { cardDraftStorageKey, useDraft } from '#components/use-composer-draft'
import { closeCardKeyboard } from '#components/use-conversation-keyboard'
import { useFileDrop } from '#components/use-file-drop'
import { WithdrawnCard } from '#components/withdrawn-card'
import type { ProposalAnswer, ProposalOption } from '#types'

type ProposalCardProps = {
  sessionId?: string
  seq: number
  title: string
  summary: string | null
  imageSources?: Readonly<Record<string, string | null>>
  options: ProposalOption[]
  answer: ProposalAnswer | null
  resolved: boolean
  resolution: 'withdrawn' | null
  sessionEndedAt?: string
  now?: Date
  isMobile: boolean
  presentation?: 'conversation' | 'pending'
  defaultChoice?: number | null
  defaultComment?: string
  onAnswer: (
    answer: ProposalAnswer,
    attachments?: readonly EncodedAttachment[],
  ) => Promise<boolean>
} & (
  | { sourceSession?: undefined; onSelectSession?: never }
  | {
      sourceSession: { id: string; title: string }
      onSelectSession: (id: string) => void
    }
)

export function ProposalCard({
  sessionId,
  seq,
  title,
  summary,
  sourceSession,
  onSelectSession,
  imageSources,
  options,
  answer,
  resolved,
  resolution,
  sessionEndedAt,
  now,
  isMobile,
  presentation = 'conversation',
  defaultChoice = null,
  defaultComment = '',
  onAnswer,
}: ProposalCardProps) {
  const sessionConversationKeyboardActive =
    useSessionConversationKeyboardActive()
  const isPending = presentation === 'pending'
  const [draftSessionId] = useState(() => sessionId ?? crypto.randomUUID())
  const conversationCardId = JSON.stringify([draftSessionId, 'proposal', seq])
  const proposalFieldId = `proposal-${useId()}`
  const attachmentState = useAttachments(
    `${sessionId ?? 'proposal'}:proposal:${String(seq)}`,
  )
  const commentDraft = useDraft(
    cardDraftStorageKey('proposal', draftSessionId, seq, 'comment'),
    answer?.comment ?? defaultComment,
  )
  const choiceDraftPrefix = `${JSON.stringify([title, summary, options])}:`
  const choiceDraft = useDraft(
    cardDraftStorageKey('proposal', draftSessionId, seq, 'choice'),
    defaultChoice === null
      ? ''
      : `${choiceDraftPrefix}${String(defaultChoice)}`,
  )
  const [submittedAnswer, setSubmittedAnswer] = useState<ProposalAnswer | null>(
    null,
  )
  const latestAnswer = answer ?? submittedAnswer
  // Legacy indexes cannot prove they belong to the displayed proposal version.
  const hasCurrentChoice = choiceDraft.draft.startsWith(choiceDraftPrefix)
  const savedChoice = Number(choiceDraft.draft.slice(choiceDraftPrefix.length))
  const selectedChoice =
    latestAnswer !== null
      ? latestAnswer.choice
      : hasCurrentChoice &&
          choiceDraft.draft !== '' &&
          Number.isInteger(savedChoice) &&
          savedChoice >= 0 &&
          savedChoice < options.length
        ? savedChoice
        : null
  const setSelectedChoice = useCallback(
    (choice: number | null) => {
      choiceDraft.updateDraft(
        choice === null ? '' : `${choiceDraftPrefix}${String(choice)}`,
      )
    },
    [choiceDraft.updateDraft, choiceDraftPrefix],
  )
  const { draft: comment, updateDraft, clearDraftIfUnchanged } = commentDraft
  const [isSubmitting, setIsSubmitting] = useState(false)
  const cardRef = useRef<HTMLElement | null>(null)
  const isWithdrawn = resolution === 'withdrawn'
  const isAnswered = latestAnswer !== null || resolved || isWithdrawn
  const settled = useContext(SettledCardContext)
  const isDisabled = isAnswered || isSubmitting || settled !== null
  // Not the local draft, which would pass for the answer given elsewhere.
  const markedChoice =
    settled !== null && latestAnswer === null ? settled.choice : selectedChoice
  const { isFileDragActive, ...fileDropHandlers } = useFileDrop(
    attachmentState.onPasteFiles,
    !isDisabled,
    true,
  )

  useEffect(() => {
    if (answer !== null || resolved || isWithdrawn) {
      setSelectedChoice(answer?.choice ?? null)
    }
  }, [answer, resolved, isWithdrawn, setSelectedChoice])

  const submitAnswer = useCallback(
    async (choice: number | null) => {
      if (
        isDisabled ||
        attachmentState.isProcessingAttachments ||
        attachmentState.hasLimitError ||
        (choice !== null && !options[choice])
      ) {
        return
      }
      closeCardKeyboard()
      const response = {
        choice,
        comment: comment.trim() === '' ? null : comment.trim(),
      }
      setIsSubmitting(true)
      try {
        await attachmentState.sendWithAttachments(async (attachments) => {
          const succeeded =
            attachments.length === 0
              ? await onAnswer(response)
              : await onAnswer(response, attachments)
          if (succeeded) {
            setSubmittedAnswer(response)
            clearDraftIfUnchanged(comment)
            choiceDraft.clearDraftIfUnchanged(choiceDraft.draft)
          }
          return succeeded
        })
      } finally {
        setIsSubmitting(false)
      }
    },
    [
      attachmentState,
      choiceDraft,
      clearDraftIfUnchanged,
      comment,
      isDisabled,
      onAnswer,
      options,
    ],
  )

  useEffect(() => {
    const onKeyDown = (event: WindowEventMap['keydown']) => {
      if (!sessionConversationKeyboardActive) return
      const target = event.target
      const targetElement = target instanceof HTMLElement ? target : null
      const targetCard = targetElement?.closest('.chat-proposal-card') ?? null
      if (
        isDisabled ||
        event.defaultPrevented ||
        (targetCard !== null && targetCard !== cardRef.current)
      ) {
        return
      }

      if (event.metaKey && event.key === 'Enter') {
        if (
          event.altKey ||
          event.ctrlKey ||
          event.shiftKey ||
          targetCard !== cardRef.current ||
          selectedChoice === null
        ) {
          return
        }
        event.preventDefault()
        void submitAnswer(selectedChoice)
        return
      }

      if (targetCard === null) {
        const answerableCards = document.querySelectorAll(
          '.chat-proposal-card[data-answerable="true"]',
        )
        const latestAnswerableCard = answerableCards.item(
          answerableCards.length - 1,
        )
        if (latestAnswerableCard !== cardRef.current) return
      }

      const choice = numberShortcutChoice(event, options.length)
      if (choice === null) return
      event.preventDefault()
      setSelectedChoice(choice)
    }

    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [
    isDisabled,
    options.length,
    sessionConversationKeyboardActive,
    selectedChoice,
    setSelectedChoice,
    submitAnswer,
  ])

  if (isWithdrawn) {
    return (
      <WithdrawnCard
        kind="Proposal"
        title={title}
        cardId={conversationCardId}
        {...(sessionEndedAt === undefined ? {} : { sessionEndedAt })}
        {...(now === undefined ? {} : { now })}
      />
    )
  }

  const status =
    latestAnswer !== null
      ? latestAnswer.choice === null
        ? 'asked for another option'
        : `chose ${options[latestAnswer.choice]?.label ?? 'an option'}`
      : resolved
        ? 'answered elsewhere'
        : 'waiting for your choice'

  return (
    <article
      className={`chat-proposal-card${isPending ? ' chat-proposal-card--pending' : ''}`}
      aria-label="Proposal"
      aria-busy={isSubmitting || attachmentState.isProcessingAttachments}
      data-mobile={isMobile ? 'true' : undefined}
      data-answerable={isDisabled ? undefined : 'true'}
      data-conversation-card-id={conversationCardId}
      ref={cardRef}
    >
      {isPending ? null : (
        <>
          <h2
            className={
              sourceSession === undefined ? undefined : 'chat-proposal-heading'
            }
          >
            {sourceSession === undefined ? (
              `Proposal · ${status}`
            ) : (
              <>
                <span>Proposal · {status} ·</span>
                <span className="chat-descendant-source">
                  <span>From</span>
                  <ConversationParentLink
                    parent={sourceSession}
                    isMobile={isMobile}
                    onSelectSession={onSelectSession}
                    ariaLabel={`Open session: ${sourceSession.title}`}
                  />
                </span>
              </>
            )}
          </h2>
          <h3>
            <MarkdownMessage asTitle="link">{title}</MarkdownMessage>
          </h3>
        </>
      )}
      {summary !== null ? (
        <MarkdownMessage
          className="chat-proposal-summary"
          {...(imageSources === undefined ? {} : { imageSources })}
        >
          {summary}
        </MarkdownMessage>
      ) : null}
      <div
        className="chat-proposal-options"
        role="radiogroup"
        aria-label="Proposal options"
      >
        {options.map((option, index) => (
          <div
            className="chat-proposal-option"
            data-selected={markedChoice === index ? 'true' : undefined}
            key={`${String(index)}-${option.label}`}
            role="presentation"
            onClick={(event) => {
              if (isDisabled || belongsToAnotherControl(event)) return
              setSelectedChoice(index)
            }}
          >
            <input
              id={`${proposalFieldId}-option-${String(index)}`}
              type="radio"
              name={proposalFieldId}
              value={String(index)}
              checked={markedChoice === index}
              disabled={isDisabled}
              onChange={() => {
                setSelectedChoice(index)
              }}
            />
            <div className="chat-proposal-option-content">
              <div className="chat-proposal-option-heading">
                <label
                  className="chat-proposal-option-label"
                  htmlFor={`${proposalFieldId}-option-${String(index)}`}
                >
                  {option.label}
                </label>
                {option.recommended ? (
                  <span className="chat-proposal-recommended">Recommended</span>
                ) : null}
              </div>
              {option.description !== null ? (
                <MarkdownMessage
                  className="chat-proposal-option-description"
                  {...(imageSources === undefined ? {} : { imageSources })}
                >
                  {option.description}
                </MarkdownMessage>
              ) : null}
              {option.pros.length > 0 || option.cons.length > 0 ? (
                <span className="chat-proposal-option-details">
                  {option.pros.map((pro) => (
                    <span className="chat-proposal-pro" key={`pro-${pro}`}>
                      + {pro}
                    </span>
                  ))}
                  {option.cons.map((con) => (
                    <span className="chat-proposal-con" key={`con-${con}`}>
                      − {con}
                    </span>
                  ))}
                </span>
              ) : null}
            </div>
          </div>
        ))}
      </div>
      {latestAnswer?.comment != null ? (
        <WithoutMarkdownCommands>
          <MarkdownMessage
            className="chat-proposal-answer-comment"
            {...(imageSources === undefined ? {} : { imageSources })}
          >
            {latestAnswer.comment}
          </MarkdownMessage>
        </WithoutMarkdownCommands>
      ) : (
        <>
          <label
            className={`chat-proposal-comment-label${isPending ? ' pending-card-comment-label' : ''}`}
            htmlFor={`${proposalFieldId}-comment`}
          >
            Comment (optional)
          </label>
          <div className="chat-card-comment-drop-zone">
            {isFileDragActive ? (
              <FileDropIndicator label="Drop files to attach" variant="card" />
            ) : null}
            <textarea
              id={`${proposalFieldId}-comment`}
              className="chat-card-comment chat-proposal-comment"
              rows={isPending && !isMobile && comment === '' ? 1 : 2}
              value={comment}
              {...(isPending ? { placeholder: 'Comment (optional)' } : {})}
              aria-label={isPending ? 'Comment (optional)' : undefined}
              // Not `isDisabled`: see `SettledCardContext`.
              disabled={isAnswered || isSubmitting}
              onPaste={(event) => {
                handleAttachmentPaste(event, attachmentState.onPasteFiles)
              }}
              {...fileDropHandlers}
              onChange={(event) => {
                updateDraft(event.currentTarget.value)
              }}
            />
          </div>
        </>
      )}
      {!isAnswered &&
      (!commentDraft.storageAvailable || !choiceDraft.storageAvailable) ? (
        <p className="conversation-error" role="status">
          Browser storage is unavailable. Drafts may not survive a page reload.
        </p>
      ) : null}
      {answer === null && !resolved ? (
        <AttachmentPreviewList
          attachments={attachmentState.attachments}
          {...(isSubmitting || isAnswered
            ? {}
            : { onRemove: attachmentState.removeAttachment })}
        />
      ) : null}
      {attachmentState.error === null ? null : (
        <p role="alert">{attachmentState.error}</p>
      )}
      <footer className="chat-proposal-footer">
        <div className="chat-proposal-actions">
          <Button
            type="button"
            variant="plain"
            className="aw-button aw-button--primary"
            disabled={
              markedChoice === null ||
              isDisabled ||
              attachmentState.isProcessingAttachments ||
              attachmentState.hasLimitError
            }
            onClick={() => {
              void submitAnswer(selectedChoice)
            }}
          >
            Choose
          </Button>
          <Button
            type="button"
            variant="plain"
            className="aw-button aw-button--outline"
            disabled={
              isDisabled ||
              attachmentState.isProcessingAttachments ||
              attachmentState.hasLimitError
            }
            onClick={() => {
              void submitAnswer(null)
            }}
          >
            Ask for another option
          </Button>
        </div>
        {!isPending || !isMobile ? (
          <span className="chat-proposal-hint">
            1 / {String(options.length)} to pick · ⌘↵ to send
          </span>
        ) : null}
      </footer>
    </article>
  )
}
