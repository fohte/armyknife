import type { QuestionPrompt } from '#types'

export function questionPromptHeader(question: QuestionPrompt, index: number) {
  return question.header === undefined || question.header.length === 0
    ? `Question ${String(index + 1)}`
    : question.header
}

// A multi-select answer is recorded as one comma-separated string.
export function recordedChoiceLabels(question: QuestionPrompt) {
  return question.answer === null
    ? []
    : question.answer
        .split(', ')
        .filter((label) =>
          question.choices.some((choice) => choice.label === label),
        )
}
