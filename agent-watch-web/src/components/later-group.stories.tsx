import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentProps, ComponentType } from 'react'

import { LaterGroup } from '#components/later-group'
import { SessionRow } from '#components/session-row'
import type { Session } from '#types'

type LaterGroupItem = ComponentProps<typeof LaterGroup>['items'][number]

const waitingItems: LaterGroupItem[] = [
  {
    id: 'https://example.test/sample/repo/pull/731',
    kind: 'pr',
    href: 'https://example.test/sample/repo/pull/731',
    reference: 'PR #731',
    title: 'Improve upload retry handling',
    state: 'Waiting',
    status: 'waiting',
  },
]

const mixedItems: LaterGroupItem[] = [
  {
    id: 'fixture-task-712',
    kind: 'task',
    href: 'https://example.test/tasks/sample-task',
    reference: 'tq #712',
    title: 'Set a retry limit',
    state: 'Waiting',
    status: 'waiting',
  },
  {
    id: 'https://example.test/sample/repo/issues/684',
    kind: 'issue',
    href: 'https://example.test/sample/repo/issues/684',
    reference: 'issue #684',
    title: 'Duplicate delivery',
    state: 'Done',
    status: 'done',
  },
]

const failedItems: LaterGroupItem[] = [
  {
    id: 'https://example.test/sample/repo/pull/733',
    kind: 'pr',
    href: 'https://example.test/sample/repo/pull/733',
    reference: 'PR #733',
    title: 'Fix duplicate uploads',
    state: 'Failed',
    status: 'failed',
  },
]

function sessionRow(
  id: string,
  title: string,
  preview: string,
  kind: 'Question' | 'Plan',
): Session {
  return {
    id,
    category: 'needs_action',
    isPaused: false,
    kind,
    title,
    preview,
    elapsedSeconds: 1800,
    unread: true,
    task: {
      id: 'sample-linked-task',
      number: 708,
      title: 'Make uploads more reliable',
      priority: 2,
    },
    repo: 'sample-org/upload-service',
    project: 'upload-service',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

const firstSession = sessionRow(
  'sample-session-a',
  'Review the retry policy',
  'Waiting for PR #731 to merge.',
  'Question',
)
const secondSession = sessionRow(
  'sample-session-b',
  'Add coverage for retries',
  'The retry scenarios are ready to review.',
  'Plan',
)

function sessionRows(isPhone: boolean) {
  return (
    <>
      <li>
        <SessionRow session={firstSession} isMobile={isPhone} />
      </li>
      <li>
        <SessionRow session={secondSession} isMobile={isPhone} />
      </li>
    </>
  )
}

const desktopViewport = (Story: ComponentType) => (
  <div style={{ width: '440px', background: '#0a0a0a' }}>
    <Story />
  </div>
)

const phoneViewport = (Story: ComponentType) => (
  <div
    className="story-mobile-layout"
    data-layout="mobile"
    style={{ width: '390px', height: '844px', background: '#0a0a0a' }}
  >
    <Story />
  </div>
)

const meta = {
  component: LaterGroup,
  args: {
    items: waitingItems,
    sessionCount: '2 sessions',
    open: true,
    onToggle: () => undefined,
    children: sessionRows(false),
  },
  argTypes: { children: { control: false } },
} satisfies Meta<typeof LaterGroup>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopWaiting: Story = {
  name: 'The desktop group shows a waiting pull request and two sessions',
  decorators: [desktopViewport],
}

export const InboxListWaiting: Story = {
  name: 'The inbox list places a waiting group in its 460-pixel column',
  decorators: [
    (Story) => (
      <div style={{ width: '460px', background: '#0a0a0a' }}>
        <Story />
      </div>
    ),
  ],
}

export const DesktopSomeWaitsAreDone: Story = {
  name: 'The desktop group shows one waiting target, one done target, and one left',
  args: {
    items: mixedItems,
    sessionCount: '1 session',
    leftCount: '1 left',
    children: sessionRows(false),
  },
  decorators: [desktopViewport],
}

export const DesktopWaitFailed: Story = {
  name: 'The desktop group marks a failed pull request',
  args: {
    items: failedItems,
    sessionCount: '2 sessions',
    children: sessionRows(false),
  },
  decorators: [desktopViewport],
}

export const DesktopGroupIsFolded: Story = {
  name: 'The folded desktop group keeps its wait summary visible',
  args: { open: false, children: null },
  decorators: [desktopViewport],
}

export const IPhoneWaiting: Story = {
  name: 'The iPhone wraps the waiting pull request state below its link',
  args: {
    size: 'phone',
    children: sessionRows(true),
  },
  decorators: [phoneViewport],
}

export const IPhoneSomeWaitsAreDone: Story = {
  name: 'The iPhone shows one waiting target, one done target, and one left',
  args: {
    size: 'phone',
    items: mixedItems,
    sessionCount: '1 session',
    leftCount: '1 left',
    children: sessionRows(true),
  },
  decorators: [phoneViewport],
}

export const IPhoneWaitFailed: Story = {
  name: 'The iPhone marks a failed pull request',
  args: {
    size: 'phone',
    items: failedItems,
    sessionCount: '2 sessions',
    children: sessionRows(true),
  },
  decorators: [phoneViewport],
}
