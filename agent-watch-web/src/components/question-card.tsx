import '#components/conversation-card.css'
import '#components/card-comment.css'
import '#components/question-card.css'

import { Button } from '@fohte/ui/button'
import {
  type KeyboardEvent,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react'

import { belongsToAnotherControl } from '#components/belongs-to-another-control'
import { numberShortcutChoice } from '#components/conversation-keyboard'
import { MarkdownMessage } from '#components/markdown-message'
import { OPEN_COMMAND } from '#components/open-command'
import { OpenInTerminalAction } from '#components/open-in-terminal-action'
import {
  questionPromptHeader,
  recordedChoiceLabels,
} from '#components/question-prompt'
import {
  parseSelections,
  serializeSelections,
} from '#components/question-selections'
import { QuestionSendError } from '#components/question-send-error'
import { useSessionConversationKeyboardActive } from '#components/session-conversation-keyboard-context'
import { SettledCardContext } from '#components/settled-card-context'
import { cardDraftStorageKey, useDraft } from '#components/use-composer-draft'
import { closeCardKeyboard } from '#components/use-conversation-keyboard'
import type { OpenInTerminalStatus, QuestionPrompt } from '#types'

type QuestionCardProps = {
  sessionId?: string
  requestId?: string
  questions: QuestionPrompt[]
  defaultAnswers?: Record<string, string>
  canAnswer: boolean
  keyboardActive?: boolean
  isMobile: boolean
  showTerminalFallback: boolean
  canOpenInTerminal: boolean
  openInTerminalStatus?: OpenInTerminalStatus
  onAnswer: (answers: Record<string, string>) => Promise<boolean>
  onSkip: () => Promise<boolean>
  onOpenInTerminal: () => void
  // A title shown above the card, which the card then does not repeat.
  titleAbove?: string
}

export function QuestionCard({
  sessionId,
  requestId,
  questions,
  defaultAnswers = {},
  canAnswer,
  keyboardActive = true,
  isMobile,
  showTerminalFallback,
  canOpenInTerminal,
  openInTerminalStatus = null,
  onAnswer,
  onSkip,
  onOpenInTerminal,
  titleAbove,
}: QuestionCardProps) {
  const sessionConversationKeyboardActive =
    useSessionConversationKeyboardActive()
  const inputId = useId()
  const cardRef = useRef<HTMLElement | null>(null)
  const [draftSessionId] = useState(() => sessionId ?? crypto.randomUUID())
  const questionCardId =
    requestId ?? questions.map((question) => question.question).join('\u0000')
  const answerDraft = useDraft(
    cardDraftStorageKey('question', draftSessionId, questionCardId, 'answers'),
    new URLSearchParams(
      Object.entries(defaultAnswers).filter(([, value]) => value !== ''),
    ).toString(),
  )
  const selectionDraft = useDraft(
    cardDraftStorageKey(
      'question',
      draftSessionId,
      questionCardId,
      'selections',
    ),
  )
  const [selected, setSelected] = useState<Record<string, string[]>>(() =>
    parseSelections(selectionDraft.draft),
  )
  const [drafts, setDrafts] = useState<Record<string, string>>(() =>
    Object.fromEntries(new URLSearchParams(answerDraft.draft).entries()),
  )
  const selectedRef = useRef(selected)
  const draftsRef = useRef(drafts)
  const [isSending, setIsSending] = useState(false)
  const [resolved, setResolved] = useState(false)
  const [sendFailed, setSendFailed] = useState(false)
  const settled = useContext(SettledCardContext)
  const isSettled = settled !== null
  // Nothing is sent from here once resolved, settled or in flight.
  const isLocked = resolved || isSettled || isSending
  const singleChoiceQuestion =
    questions.length === 1 && questions[0]?.multi_select === false
      ? questions[0]
      : undefined
  const showNumberShortcuts =
    !isMobile &&
    keyboardActive &&
    canAnswer &&
    singleChoiceQuestion !== undefined &&
    !isLocked
  // A settled card keeps the controls it had, and gains none.
  const controlsRef = useRef({ composer: false, actions: false })
  if (!isSettled) {
    controlsRef.current = {
      composer: canAnswer,
      actions: canAnswer && !resolved,
    }
  }
  const controls = controlsRef.current

  const answers = () =>
    Object.fromEntries(
      questions.map((question) => {
        const choices = selected[question.question] ?? []
        const draft = drafts[question.question]?.trim() ?? ''
        return [
          question.question,
          choices.length > 0
            ? question.multi_select
              ? choices.join(', ')
              : (choices[0] ?? '')
            : draft,
        ]
      }),
    )

  const canSubmit =
    canAnswer &&
    !isLocked &&
    questions.every((question) => (answers()[question.question] ?? '') !== '')

  const updateAnswerDraft = (question: string, value: string) => {
    const next = { ...draftsRef.current, [question]: value }
    draftsRef.current = next
    setDrafts(next)
    answerDraft.updateDraft(
      new URLSearchParams(
        Object.entries(next).filter(([, value]) => value !== ''),
      ).toString(),
    )
  }

  const updateSelections = (
    update: (current: Record<string, string[]>) => Record<string, string[]>,
  ) => {
    const next = update(selectedRef.current)
    selectedRef.current = next
    setSelected(next)
    const serialized = serializeSelections(next)
    selectionDraft.updateDraft(serialized)
    return serialized
  }

  const sendAnswers = (
    answerValues: Record<string, string>,
    sentSelections = selectionDraft.draft,
  ) => {
    if (!canAnswer || isLocked) return
    closeCardKeyboard()
    const sentDraft = answerDraft.draft
    setIsSending(true)
    void onAnswer(answerValues)
      .then((sent) => {
        setResolved(sent)
        setSendFailed(!sent)
        if (sent) {
          answerDraft.clearDraftIfUnchanged(sentDraft)
          selectionDraft.clearDraftIfUnchanged(sentSelections)
        }
      })
      .finally(() => {
        setIsSending(false)
      })
  }

  const toggleChoice = (question: QuestionPrompt, label: string) => {
    setSendFailed(false)
    updateAnswerDraft(question.question, '')
    updateSelections((current) => {
      const currentChoices = current[question.question] ?? []
      const nextChoices = question.multi_select
        ? currentChoices.includes(label)
          ? currentChoices.filter((choice) => choice !== label)
          : [...currentChoices, label]
        : [label]
      return { ...current, [question.question]: nextChoices }
    })
  }

  const answerSingleChoice = (question: QuestionPrompt, label: string) => {
    if (!canAnswer || isLocked) return
    setSendFailed(false)
    updateAnswerDraft(question.question, '')
    const sentSelections = updateSelections((current) => ({
      ...current,
      [question.question]: [label],
    }))
    sendAnswers({ [question.question]: label }, sentSelections)
  }

  const submitAnswers = () => {
    if (!canSubmit) return
    sendAnswers(answers())
  }

  const skipQuestions = () => {
    if (!canAnswer || isLocked) return
    closeCardKeyboard()
    const sentDraft = answerDraft.draft
    const sentSelections = selectionDraft.draft
    setIsSending(true)
    void onSkip()
      .then((skipped) => {
        setResolved(skipped)
        setSendFailed(!skipped)
        if (skipped) {
          answerDraft.clearDraftIfUnchanged(sentDraft)
          selectionDraft.clearDraftIfUnchanged(sentSelections)
        }
      })
      .finally(() => {
        setIsSending(false)
      })
  }

  useEffect(() => {
    if (!showNumberShortcuts) return
    const onQuestionKeyDown = (event: WindowEventMap['keydown']) => {
      if (!sessionConversationKeyboardActive) return
      const targetElement =
        event.target instanceof HTMLElement ? event.target : null
      // A number typed on an ended question must not answer a pending one.
      const targetCard =
        targetElement?.closest(
          '.chat-question-card, .chat-ended-question-card',
        ) ?? null
      const targetProposalCard =
        targetElement?.closest('.chat-proposal-card') ?? null
      if (targetCard === null && targetProposalCard !== null) return
      if (targetCard !== null) {
        if (targetCard !== cardRef.current) return
      } else {
        const answerableCards = document.querySelectorAll(
          '.chat-question-card[data-answerable-single-choice="true"]',
        )
        if (
          answerableCards.item(answerableCards.length - 1) !== cardRef.current
        ) {
          return
        }
      }

      const choice = numberShortcutChoice(
        event,
        singleChoiceQuestion.choices.length,
      )
      if (choice === null) return
      const selectedChoice = singleChoiceQuestion.choices[choice]
      if (selectedChoice === undefined) return
      event.preventDefault()
      answerSingleChoice(singleChoiceQuestion, selectedChoice.label)
    }

    window.addEventListener('keydown', onQuestionKeyDown)
    return () => {
      window.removeEventListener('keydown', onQuestionKeyDown)
    }
  }, [
    answerSingleChoice,
    keyboardActive,
    sessionConversationKeyboardActive,
    sessionId,
    showNumberShortcuts,
    singleChoiceQuestion,
  ])

  const handleKeyDownCapture = (event: KeyboardEvent<HTMLElement>) => {
    if (
      !sessionConversationKeyboardActive ||
      event.key !== 'Escape' ||
      event.target instanceof HTMLTextAreaElement ||
      // A portaled dialog (image lightbox, reference sheet) closes itself, but
      // React still bubbles its keys to the card.
      (event.target instanceof Node &&
        !event.currentTarget.contains(event.target)) ||
      (event.target instanceof Element &&
        event.target.closest(OPEN_COMMAND) !== null) ||
      !canAnswer ||
      isLocked
    ) {
      return
    }
    event.preventDefault()
    event.stopPropagation()
    skipQuestions()
  }

  return (
    <article
      className="chat-question-card"
      data-has-unanswered-question={
        questions.some((question) => question.answer === null)
          ? 'true'
          : undefined
      }
      data-answerable-single-choice={showNumberShortcuts ? 'true' : undefined}
      onKeyDownCapture={handleKeyDownCapture}
      ref={cardRef}
    >
      {titleAbove === undefined ? <h2>Question</h2> : null}
      {canAnswer &&
      !resolved &&
      (!answerDraft.storageAvailable || !selectionDraft.storageAvailable) ? (
        <p className="conversation-error" role="status">
          Browser storage is unavailable. Drafts may not survive a page reload.
        </p>
      ) : null}
      {showTerminalFallback && !isSettled ? (
        <div className="conversation-terminal-fallback">
          <span>Answer in terminal to continue.</span>
          {canOpenInTerminal ? (
            <OpenInTerminalAction
              status={openInTerminalStatus}
              onClick={onOpenInTerminal}
              announce={false}
            />
          ) : null}
        </div>
      ) : null}
      {questions.map((asked, questionIndex) => {
        // Once settled, the answer given wherever that was, not the selection.
        const question = {
          ...asked,
          answer: settled?.answers?.[questionIndex] ?? asked.answer,
        }
        const selectedChoices = isSettled
          ? []
          : (selected[question.question] ?? [])
        const hasRecordedAnswer = question.answer !== null
        const recordedChoices = recordedChoiceLabels(question)
        const selectedLabels =
          selectedChoices.length > 0 ? selectedChoices : recordedChoices
        const draftId = `${inputId}-${String(questionIndex)}`

        return (
          <section
            className="chat-question-prompt"
            key={`${String(questionIndex)}-${question.question}`}
          >
            <h3>{questionPromptHeader(question, questionIndex)}</h3>
            {/* The title above shows a question on one line in full. */}
            {questions.length === 1 &&
            question.question === titleAbove &&
            !question.question.includes('\n') ? null : (
              <MarkdownMessage className="chat-question-text">
                {question.question}
              </MarkdownMessage>
            )}
            {question.multi_select ? (
              <p className="chat-question-multi-select">
                Select one or more choices.
              </p>
            ) : null}
            <div className="chat-question-choices">
              {question.choices.map((choice, choiceIndex) => {
                const isSelected = selectedLabels.includes(choice.label)
                const description = choice.description ?? ''
                const hasDescription = description.length > 0
                const hasShortcut = showNumberShortcuts && choiceIndex < 9
                const choiceId = `${inputId}-choice-${String(questionIndex)}-${String(choiceIndex)}`
                const descriptionId = hasDescription
                  ? `${inputId}-description-${String(questionIndex)}-${String(choiceIndex)}`
                  : undefined
                const selectChoice = () => {
                  if (!canAnswer || isLocked) return
                  if (singleChoiceQuestion !== undefined) {
                    answerSingleChoice(question, choice.label)
                  } else {
                    toggleChoice(question, choice.label)
                  }
                }
                return (
                  <div
                    className={`chat-question-choice-row${isSelected ? ' is-selected' : hasRecordedAnswer ? ' is-unselected' : ''}${hasDescription ? ' has-description' : ''}${hasShortcut ? ' has-shortcut' : ''}`}
                    key={`${String(choiceIndex)}-${choice.label}`}
                  >
                    <Button
                      type="button"
                      variant="plain"
                      className={
                        isSelected
                          ? 'is-selected'
                          : hasRecordedAnswer
                            ? 'is-unselected'
                            : undefined
                      }
                      aria-labelledby={choiceId}
                      aria-pressed={isSelected}
                      {...(descriptionId === undefined
                        ? {}
                        : { 'aria-describedby': descriptionId })}
                      disabled={!canAnswer || isLocked}
                      onClick={selectChoice}
                    />
                    <div className="chat-question-choice-content" id={choiceId}>
                      {hasShortcut ? <kbd>{choiceIndex + 1}</kbd> : null}
                      <span className="chat-question-choice-text">
                        <MarkdownMessage inline>{choice.label}</MarkdownMessage>
                      </span>
                      {isSelected ? (
                        <span
                          className="chat-question-choice-check"
                          aria-hidden="true"
                        >
                          ✓
                        </span>
                      ) : null}
                    </div>
                    {hasDescription ? (
                      <div
                        className="chat-question-choice-description"
                        id={descriptionId}
                        onClick={(event) => {
                          if (!belongsToAnotherControl(event)) selectChoice()
                        }}
                      >
                        <MarkdownMessage>{description}</MarkdownMessage>
                      </div>
                    ) : null}
                  </div>
                )
              })}
            </div>
            {/* Stays once settled, so what is being typed keeps the focus. */}
            {controls.composer ? (
              <div className="chat-question-composer">
                <label htmlFor={draftId}>Or enter your own answer</label>
                <textarea
                  id={draftId}
                  className="chat-card-comment"
                  value={drafts[question.question] ?? ''}
                  disabled={resolved || isSending}
                  rows={2}
                  onChange={(event) => {
                    const draft = event.currentTarget.value
                    setSendFailed(false)
                    updateSelections((current) => ({
                      ...current,
                      [question.question]: [],
                    }))
                    updateAnswerDraft(question.question, draft)
                  }}
                />
              </div>
            ) : null}
            {hasRecordedAnswer && selectedLabels.length === 0 ? (
              <p className="chat-question-answer">Answer: {question.answer}</p>
            ) : null}
          </section>
        )
      })}
      {sendFailed ? <QuestionSendError /> : null}
      {controls.actions ? (
        <div className="chat-question-actions">
          <Button
            type="button"
            variant="plain"
            className="aw-button aw-button--outline"
            disabled={isSettled || isSending}
            onClick={skipQuestions}
          >
            No answer (Esc)
          </Button>
          <Button
            type="button"
            variant="plain"
            className="aw-button aw-button--primary"
            disabled={!canSubmit}
            onClick={submitAnswers}
          >
            Send answers
          </Button>
        </div>
      ) : null}
    </article>
  )
}
