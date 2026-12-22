import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { EndedQuestionCard } from '#components/ended-question-card'
import type { QuestionPrompt } from '#types'

const retention: QuestionPrompt = {
  header: 'Retention',
  question: 'How long should the sample logs be kept?',
  choices: [{ label: '30 days' }, { label: '90 days' }, { label: '1 year' }],
  multi_select: false,
  answer: null,
}

const cleanup: QuestionPrompt = {
  header: 'Cleanup time',
  question:
    'When should the job that removes old sample logs run, given that it shares a disk with the nightly report export?',
  choices: [
    { label: 'Every day at 03:00' },
    { label: 'Every Sunday at 03:00' },
    { label: 'Only by hand' },
  ],
  multi_select: false,
  answer: null,
}

const partlyAnswered = [{ ...retention, answer: '90 days' }, cleanup]

const desktopFrame: Decorator = (Story) => (
  <div style={{ width: 'min(672px, calc(100vw - 32px))', margin: '0 auto' }}>
    <Story />
  </div>
)

const phoneFrame: Decorator = (Story) => (
  <div
    className="conversation-pane"
    data-mobile="true"
    style={{ width: '390px', height: '844px', padding: '0 16px' }}
  >
    <Story />
  </div>
)

const meta = {
  component: EndedQuestionCard,
  args: { questions: [retention] },
} satisfies Meta<typeof EndedQuestionCard>

export default meta
type Story = StoryObj<typeof meta>

export const Folded: Story = {
  name: 'An ended question without an answer folds into one row',
  decorators: [desktopFrame],
}

export const Open: Story = {
  name: 'An opened ended question says it is closed and lists the choices',
  args: { defaultOpen: true },
  decorators: [desktopFrame],
}

export const PartlyAnswered: Story = {
  name: 'A partly answered row counts the answers and shows the unanswered prompt',
  args: { questions: partlyAnswered },
  decorators: [desktopFrame],
}

export const PartlyAnsweredOpen: Story = {
  name: 'An opened partly answered question keeps the chosen answer checked',
  args: { questions: partlyAnswered, defaultOpen: true },
  decorators: [desktopFrame],
}

export const TypedAnswerAndDescriptions: Story = {
  name: 'An opened ended question shows choice descriptions and a typed answer',
  args: {
    defaultOpen: true,
    questions: [
      {
        header: 'Export format',
        question: 'Which format should the sample export use?',
        choices: [
          { label: 'CSV', description: 'Opens in any spreadsheet.' },
          { label: 'JSON', description: 'Keeps nested fields.' },
        ],
        multi_select: false,
        answer: 'One file per day, please.',
      },
      cleanup,
    ],
  },
  decorators: [desktopFrame],
}

export const FoldedOnAPhone: Story = {
  name: 'A phone shows an ended question as one row with the text cut off',
  args: { questions: [cleanup] },
  decorators: [phoneFrame],
}

export const OpenOnAPhone: Story = {
  name: 'A phone shows an opened ended question with taller choices',
  args: { defaultOpen: true },
  decorators: [phoneFrame],
}

export const PartlyAnsweredOnAPhone: Story = {
  name: 'A phone row counts the answers of a partly answered question',
  args: { questions: partlyAnswered },
  decorators: [phoneFrame],
}
