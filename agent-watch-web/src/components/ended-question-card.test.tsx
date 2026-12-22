import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { EndedQuestionCard } from '#components/ended-question-card'
import type { QuestionPrompt } from '#types'

let container: HTMLDivElement
let root: Root | null = null

function prompt(
  question: string,
  answer: string | null = null,
): QuestionPrompt {
  return {
    header: 'Retention',
    question,
    choices: [{ label: '30 days' }, { label: '90 days' }],
    multi_select: false,
    answer,
  }
}

function render(questions: QuestionPrompt[]) {
  root ??= createRoot(container)
  act(() => {
    root?.render(<EndedQuestionCard questions={questions} />)
  })
}

function toggle(): HTMLButtonElement {
  const button = container.querySelector<HTMLButtonElement>(
    '.chat-ended-question-toggle',
  )
  if (button === null) throw new Error('Expected the row was not rendered')
  return button
}

async function pressRow() {
  await act(async () => userEvent.click(toggle()))
}

function snapshot() {
  return {
    expanded: toggle().getAttribute('aria-expanded'),
    row: {
      label: toggle().querySelector('strong')?.textContent,
      text: toggle().querySelector('span')?.textContent,
    },
    notice: container.querySelector('.chat-ended-question-notice')?.textContent,
    prompts: Array.from(
      container.querySelectorAll('.chat-ended-question-prompt'),
      (section) => ({
        question: section.querySelector('.chat-ended-question-text')
          ?.textContent,
        choices: Array.from(
          section.querySelectorAll('.chat-ended-question-choices > li'),
          (choice) => ({
            text: choice.textContent,
            selected: choice.classList.contains('is-selected'),
          }),
        ),
        answer: section.querySelector('.chat-ended-question-answer')
          ?.textContent,
      }),
    ),
    controls: container.querySelectorAll('button, input, textarea').length,
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('opens on a press and folds again on the next one', async () => {
  render([prompt('How long should sample logs be kept?')])
  const folded = snapshot()

  await pressRow()
  const opened = snapshot()
  await pressRow()

  const states = () => ({ folded, opened, foldedAgain: snapshot() })
  const row = {
    label: 'Question ended · No answer',
    text: 'How long should sample logs be kept?',
  }
  const closed = {
    expanded: 'false',
    row,
    notice: undefined,
    prompts: [],
    controls: 1,
  }
  expect(states()).toEqual({
    folded: closed,
    opened: {
      expanded: 'true',
      row,
      notice: 'This question is closed. To answer now, send a message.',
      prompts: [
        {
          question: 'How long should sample logs be kept?',
          choices: [
            { text: '30 days', selected: false },
            { text: '90 days', selected: false },
          ],
          answer: undefined,
        },
      ],
      controls: 1,
    },
    foldedAgain: closed,
  })
})

it.each([
  {
    name: 'none of the prompts was answered',
    questions: [prompt('First prompt?'), prompt('Second prompt?')],
    row: { label: 'Question ended · No answer', text: 'First prompt?' },
  },
  {
    name: 'only the first prompt was answered',
    questions: [prompt('First prompt?', '90 days'), prompt('Second prompt?')],
    row: {
      label: 'Question ended · 1 of 2 answered',
      text: 'Second prompt?',
    },
  },
  {
    name: 'two prompts are still unanswered',
    questions: [
      prompt('First prompt?', '90 days'),
      prompt('Second prompt?'),
      prompt('Third prompt?'),
    ],
    row: {
      label: 'Question ended · 1 of 3 answered',
      text: 'Second prompt?',
    },
  },
  {
    name: 'the prompt has Markdown',
    questions: [prompt('Keep **sample** logs?')],
    row: {
      label: 'Question ended · No answer',
      text: 'Keep **sample** logs?',
    },
  },
])('summarizes the row when $name', ({ questions, row }) => {
  render(questions)

  expect(snapshot().row).toEqual(row)
})

it('keeps the recorded choices checked and shows a typed answer', async () => {
  render([
    prompt('First prompt?', '90 days'),
    prompt('Second prompt?', 'Until the next release'),
    prompt('Third prompt?'),
    { ...prompt('Fourth prompt?', '30 days, 90 days'), multi_select: true },
  ])

  await pressRow()

  expect(snapshot().prompts).toEqual([
    {
      question: 'First prompt?',
      choices: [
        { text: '30 days', selected: false },
        { text: '90 days✓', selected: true },
      ],
      answer: undefined,
    },
    {
      question: 'Second prompt?',
      choices: [
        { text: '30 days', selected: false },
        { text: '90 days', selected: false },
      ],
      answer: 'Answer: Until the next release',
    },
    {
      question: 'Third prompt?',
      choices: [
        { text: '30 days', selected: false },
        { text: '90 days', selected: false },
      ],
      answer: undefined,
    },
    {
      question: 'Fourth prompt?',
      choices: [
        { text: '30 days✓', selected: true },
        { text: '90 days✓', selected: true },
      ],
      answer: undefined,
    },
  ])
})
