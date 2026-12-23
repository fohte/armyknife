import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentProps, ComponentType } from 'react'

import { LaterGroup } from '#components/later-group'
import { SessionRow } from '#components/session-row'
import type { Session } from '#types'

type LaterGroupTarget = ComponentProps<typeof LaterGroup>['target']

const waitingTarget: LaterGroupTarget = {
  kind: 'pr',
  href: 'https://example.test/sample/repo/pull/731',
  reference: 'PR #731',
  title: 'Improve upload retry handling',
  state: 'Waiting',
}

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
    target: waitingTarget,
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

export const DesktopWaitingForApproval: Story = {
  name: 'The desktop group shows a pull request waiting for approval',
  args: { target: { ...waitingTarget, state: 'Waiting for approval' } },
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
