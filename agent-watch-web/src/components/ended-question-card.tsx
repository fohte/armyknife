import '#components/ended-question-card.css'

import { ChevronRight } from 'lucide-react'
import { useState } from 'react'

import { MarkdownMessage } from '#components/markdown-message'
import {
  questionPromptHeader,
  recordedChoiceLabels,
} from '#components/question-prompt'
import type { QuestionPrompt } from '#types'

type EndedQuestionCardProps = {
  questions: QuestionPrompt[]
  defaultOpen?: boolean
}

export function EndedQuestionCard({
  questions,
  defaultOpen = false,
}: EndedQuestionCardProps) {
  const [open, setOpen] = useState(defaultOpen)
  const unanswered = questions.filter((question) => question.answer === null)
  const answeredCount = questions.length - unanswered.length
  const progress =
    answeredCount === 0
      ? 'No answer'
      : `${String(answeredCount)} of ${String(questions.length)} answered`

  return (
    <article className="chat-ended-question-card">
      <button
        type="button"
        className="chat-ended-question-toggle"
        aria-expanded={open}
        onClick={() => {
          setOpen(!open)
        }}
      >
        <strong>{`Question ended · ${progress}`}</strong>
        <span>{unanswered[0]?.question}</span>
        <ChevronRight aria-hidden="true" size={14} />
      </button>
      {open ? (
        <>
          <p className="chat-ended-question-notice">
            This question is closed. To answer now, send a message.
          </p>
          {questions.map((question, questionIndex) => {
            const recordedLabels = recordedChoiceLabels(question)

            return (
              <section
                className="chat-ended-question-prompt"
                key={`${String(questionIndex)}-${question.question}`}
              >
                <h3>{questionPromptHeader(question, questionIndex)}</h3>
                <MarkdownMessage className="chat-ended-question-text">
                  {question.question}
                </MarkdownMessage>
                <ul className="chat-ended-question-choices">
                  {question.choices.map((choice, choiceIndex) => {
                    const isSelected = recordedLabels.includes(choice.label)
                    const description = choice.description ?? ''

                    return (
                      <li
                        className={isSelected ? 'is-selected' : undefined}
                        key={`${String(choiceIndex)}-${choice.label}`}
                      >
                        <div className="chat-ended-question-choice-label">
                          <MarkdownMessage inline>
                            {choice.label}
                          </MarkdownMessage>
                          {isSelected ? (
                            <span role="img" aria-label="Selected">
                              ✓
                            </span>
                          ) : null}
                        </div>
                        {description.length > 0 ? (
                          <MarkdownMessage className="chat-ended-question-choice-description">
                            {description}
                          </MarkdownMessage>
                        ) : null}
                      </li>
                    )
                  })}
                </ul>
                {question.answer !== null && recordedLabels.length === 0 ? (
                  <p className="chat-ended-question-answer">
                    Answer: {question.answer}
                  </p>
                ) : null}
              </section>
            )
          })}
        </>
      ) : null}
    </article>
  )
}
