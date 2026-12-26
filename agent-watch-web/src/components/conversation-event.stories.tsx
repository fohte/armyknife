import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationEvent } from '#components/conversation-event'
import type { UntilDoneTarget } from '#types'

const pullRequest: UntilDoneTarget = {
  id: 'https://example.test/org/service/pull/12',
  kind: 'github_pull_request',
  reference: 'https://example.test/org/service/pull/12',
  title: 'Retry uploads after a rate limit',
  url: 'https://example.test/org/service/pull/12',
  state: 'waiting',
}

const issue: UntilDoneTarget = {
  id: 'https://example.test/org/service/issues/34',
  kind: 'github_issue',
  reference: 'https://example.test/org/service/issues/34',
  title: 'Record why an upload was retried, with the status code and delay',
  url: 'https://example.test/org/service/issues/34',
  state: 'waiting',
}

const task: UntilDoneTarget = {
  id: 'fixture-task-58',
  kind: 'tq_task',
  reference: '58',
  title: 'Prepare an imaginary announcement',
  url: null,
  state: 'waiting',
}

function setLine(targets: UntilDoneTarget[]) {
  return {
    type: 'event' as const,
    kind: 'armyknife' as const,
    text: 'Later until fixture targets',
    failed: false,
    timestamp: '2030-05-02T10:00:00.000Z',
    targets,
    setAt: '2030-05-02T10:00:00.000Z',
  }
}

const meta = {
  component: ConversationEvent,
  args: { now: new Date('2030-05-02T10:05:00.000Z') },
} satisfies Meta<typeof ConversationEvent>

export default meta
type Story = StoryObj<typeof meta>

export const LaterUntilMerged: Story = {
  name: 'The divider links the pull request the session waits to be merged',
  args: { message: setLine([pullRequest]) },
}

export const LaterUntilSeveral: Story = {
  name: 'A long divider wraps and names what each of three targets waits for',
  args: {
    message: setLine([{ ...pullRequest, condition: 'approved' }, issue, task]),
  },
}

export const LaterUntilUntitled: Story = {
  name: 'The divider links a pull request without a title by its number alone',
  args: { message: setLine([{ ...pullRequest, title: '' }]) },
}

export const SystemEvent: Story = {
  name: 'A failed system event is a short centered line without rules',
  args: {
    message: {
      type: 'event',
      kind: 'system',
      text: 'A synthetic operation was blocked.',
      failed: true,
      timestamp: '2030-05-02T10:00:00.000Z',
    },
  },
}

export const OldTodoAnswer: Story = {
  name: 'A to-do answer without its parts wraps in the middle with its whole text',
  args: {
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'The user rejected the to-do: Remove the old queue. A job still reads from it, so remove it next month. List the jobs that use it first.',
      failed: false,
      timestamp: '2030-05-02T09:12:00.000Z',
    },
  },
}
