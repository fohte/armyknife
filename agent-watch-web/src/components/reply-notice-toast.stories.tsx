import '#components/async-action-feedback-host.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { ReplyNoticeToast } from '#components/reply-notice-toast'
import type { ReplyNotice, ReplyToastEntry } from '#reply-notices'

function entry(
  sessionId: string,
  kind: string,
  detail: string | null,
): ReplyToastEntry {
  const notice: ReplyNotice = {
    replyId: `example-reply-${sessionId}`,
    sessionId,
    sessionTitle: 'Review the example service update',
    kind,
    iconKind: kind === 'To-do' ? 'Todo' : kind,
    detail,
    ...(kind === 'Review' ? { documentId: 'example-review-document' } : {}),
    sortAt: 1_800_000_000_000,
  }
  return { notice }
}

const question = entry(
  'example-question-session',
  'Question',
  'Which retry limit should the service use?',
)

const meta = {
  title: 'Notifications/ReplyNoticeToast',
  component: ReplyNoticeToast,
  args: {
    entries: [question],
    grouped: false,
    onOpen: () => undefined,
    onDismiss: () => undefined,
    onDismissAll: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        className="async-action-toast-stack"
        style={{
          position: 'static',
          width: 'min(360px, calc(100vw - 32px))',
          maxHeight: 'none',
          overflow: 'visible',
          pointerEvents: 'auto',
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof ReplyNoticeToast>

export default meta
type Story = StoryObj<typeof meta>

export const Question: Story = {
  name: 'The question toast shows its item title.',
}

export const QuestionOnIPhone: Story = {
  name: 'The question toast fills its Open button on iPhone.',
  args: { entries: [question] },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const Approve: Story = {
  name: 'The approval toast uses the approval icon.',
  args: {
    entries: [
      entry('example-approve-session', 'Approve', 'Run the example check?'),
    ],
  },
}

export const Proposal: Story = {
  name: 'The proposal toast uses the proposal icon.',
  args: {
    entries: [
      entry(
        'example-proposal-session',
        'Proposal',
        'Switch the example endpoint?',
      ),
    ],
  },
}

export const Todo: Story = {
  name: 'The to-do toast uses the to-do label.',
  args: {
    entries: [
      entry('example-todo-session', 'To-do', 'Review the example dashboard.'),
    ],
  },
}

export const Review: Story = {
  name: 'The review toast offers to open its document.',
  args: {
    entries: [
      entry(
        'example-review-session',
        'Review',
        'Review the example release draft.',
      ),
    ],
  },
}

export const Plan: Story = {
  name: 'The plan toast uses the plan icon.',
  args: {
    entries: [
      entry(
        'example-plan-session',
        'Plan',
        'Inspect the example migration plan.',
      ),
    ],
  },
}

export const Error: Story = {
  name: 'The error toast marks its message in red.',
  args: {
    entries: [
      entry(
        'example-error-session',
        'Error',
        'The example command stopped before completion.',
      ),
    ],
  },
}

export const Merge: Story = {
  name: 'The merge toast uses the merge icon.',
  args: {
    entries: [
      entry('example-merge-session', 'Merge', 'The example update is ready.'),
    ],
  },
}

export const Replied: Story = {
  name: 'The reply-only toast shows the first reply line.',
  args: {
    entries: [
      entry(
        'example-replied-session',
        'Replied',
        'The example request is ready.',
      ),
    ],
  },
}

export const RepliedWithoutText: Story = {
  name: 'The reply-only toast hides an empty reply line.',
  args: { entries: [entry('example-empty-reply-session', 'Replied', null)] },
}

const groupedEntries = [
  entry('example-first-session', 'Review', 'Review the first example draft.'),
  entry(
    'example-second-session',
    'Question',
    'Choose a timeout for the example service.',
  ),
  entry('example-third-session', 'Replied', 'The example update is ready.'),
]

export const GroupedOnDesktop: Story = {
  name: 'Three overlapping sessions share one desktop toast.',
  args: { entries: groupedEntries, grouped: true },
}

export const GroupedOnIPhone: Story = {
  name: 'The grouped toast keeps each row easy to tap on iPhone.',
  args: { entries: groupedEntries, grouped: true },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const GroupedWithOneSession: Story = {
  name: 'A grouped toast stays grouped with one remaining session.',
  args: { entries: groupedEntries.slice(0, 1), grouped: true },
}
