import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxItemList } from '#components/inbox-item-list'
import { groupInboxItems, listInboxItems } from '#inbox-items'
import type { Session, WaitingItem } from '#types'

const ago = (seconds: number) =>
  new Date(Date.now() - seconds * 1_000).toISOString()

function session(
  id: string,
  project: string,
  waitingItems: WaitingItem[],
  isToday = false,
): Session {
  return {
    id,
    category: 'needs_action',
    isPaused: false,
    kind: null,
    title: `Review changes for ${project}`,
    preview: null,
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: `example/${project}`,
    project,
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    isToday,
    waitingItems,
  }
}

const items = listInboxItems([
  session(
    'sample-starred',
    'service',
    [
      { kind: 'Question', since: ago(8), title: 'Stop after three retries?' },
      { kind: 'Todo', since: ago(180), seq: 1, title: 'Try it on staging' },
    ],
    true,
  ),
  session('sample-web', 'web-app', [
    { kind: 'Plan', since: ago(300), title: 'Plan for a staged rollout' },
  ]),
  session('sample-observability', 'observability', [
    {
      kind: 'Proposal',
      since: ago(720),
      seq: 2,
      title: 'Where to send alerts',
    },
  ]),
])
const firstKey = items[0]?.key ?? null

const meta = {
  component: InboxItemList,
  args: {
    groups: groupInboxItems(items, 'updated'),
    selectedId: 'sample-starred',
    selectedGroupId: firstKey,
    onSelect: () => undefined,
    isMobile: false,
  },
  decorators: [
    (Story, context) => (
      <div
        className={
          context.args.isMobile
            ? 'story-mobile-layout'
            : 'story-inbox-container'
        }
        data-layout={context.args.isMobile ? 'mobile' : 'desktop'}
        // The groups stack as in the Inbox, not side by side as flex items.
        style={{ display: 'block', width: context.args.isMobile ? 390 : 460 }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxItemList>

export default meta
type Story = StoryObj<typeof meta>

export const StarredAndOthers: Story = {
  name: 'Starred items come before the others and only the selected item is highlighted',
}

export const SettledItem: Story = {
  name: 'A settled item stays selected in grey, outside the count of its group',
  args: {
    ...(firstKey === null
      ? {}
      : { settled: { key: firstKey, label: 'Answered' } }),
  },
}

export const ProjectHeadings: Story = {
  name: 'The project sort puts a heading over the items of each project',
  args: {
    groups: groupInboxItems(items, 'project'),
    groupByProject: true,
  },
}

export const IPhone: Story = {
  name: 'The iPhone lists the items under the same headings',
  args: { isMobile: true, selectedId: null },
}
