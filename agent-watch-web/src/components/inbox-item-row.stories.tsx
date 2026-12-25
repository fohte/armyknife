import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxItemRow } from '#components/inbox-item-row'
import type { InboxItem } from '#inbox-items'
import type { Session, WaitingItem } from '#types'

const ago = (seconds: number) =>
  new Date(Date.now() - seconds * 1_000).toISOString()

function item(
  waiting: Partial<WaitingItem> = {},
  session: Partial<Session> = {},
): InboxItem {
  return {
    key: 'sample-item',
    session: {
      id: 'sample-session',
      category: 'needs_action',
      isPaused: false,
      kind: 'Question',
      title: 'Rework the notification resend',
      preview: null,
      elapsedSeconds: 8,
      unread: false,
      task: null,
      repo: 'example/service',
      project: 'sample project',
      parent: null,
      ancestorSessionIds: [],
      pullRequest: null,
      ...session,
    },
    waiting: {
      kind: 'Question',
      since: ago(8),
      title: 'Should retries stop after three attempts?',
      ...waiting,
    },
  }
}

const meta = {
  component: InboxItemRow,
  args: { item: item() },
  decorators: [
    (Story, context) => (
      <div style={{ width: context.args.isMobile === true ? 390 : 460 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxItemRow>

export default meta
type Story = StoryObj<typeof meta>

export const Question: Story = {
  name: 'A question shows its title, its session and repository, and its age',
}

export const ErrorItem: Story = {
  name: 'An error marks only its kind in red',
  args: {
    item: item({
      kind: 'Error',
      since: ago(240),
      title: 'Tests exited with code 101',
    }),
  },
}

export const Todo: Story = {
  name: 'A to-do names its kind To-do',
  args: {
    item: item({ kind: 'Todo', since: ago(180), title: 'Try it on staging' }),
  },
}

export const LongTextWithoutRepository: Story = {
  name: 'A long title is cut off and a session without a repository shows its title alone',
  args: {
    item: item(
      {
        title:
          'Should a notification that never arrives after every retry be dropped without telling anyone?',
      },
      { repo: '' },
    ),
  },
}

export const FailedWait: Story = {
  name: 'A failed wait adds its reason in red under the session',
  args: {
    item: item(
      {},
      {
        untilDoneNeedsAction: true,
        untilDoneResult: {
          outcome: 'failed',
          taskId: 'fixture-wait',
          targets: [],
          occurredAt: ago(1),
          reason: 'The pull request closed before merging.',
        },
      },
    ),
  },
}

export const ResumedWait: Story = {
  name: 'A finished wait says what finished under the session',
  args: {
    item: item(
      {},
      {
        untilDoneResult: {
          outcome: 'resumed',
          taskId: 'fixture-wait',
          targets: [
            {
              id: 'https://example.test/org/service/pull/6817',
              kind: 'github_pull_request',
              reference: 'https://example.test/org/service/pull/6817',
              title: 'Retry uploads after a rate limit',
              url: 'https://example.test/org/service/pull/6817',
              state: 'resolved',
            },
          ],
          occurredAt: ago(1),
        },
      },
    ),
  },
}

export const Closing: Story = {
  name: 'A row whose session is being closed shows a spinner',
  args: { closing: true },
}

export const Settled: Story = {
  name: 'A settled item turns grey and says how it ended in place of its kind',
  args: { settledLabel: 'Answered' },
}

export const IPhone: Story = {
  name: 'The iPhone row is roomier with larger text',
  args: { isMobile: true },
}

const mergeItem = item({
  kind: 'Merge',
  since: ago(540),
  title: 'PR #2057 Log the result of each resend',
})

export const Merge: Story = {
  name: 'A pull request to merge names its kind Merge',
  args: { item: mergeItem },
}

export const IPhoneMerge: Story = {
  name: 'The iPhone row of a pull request to merge',
  args: { item: mergeItem, isMobile: true },
}
