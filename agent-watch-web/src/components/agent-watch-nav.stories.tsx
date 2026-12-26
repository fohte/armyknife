import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { AgentWatchNav } from '#components/agent-watch-nav'
import { noNavFolds } from '#components/nav-folds-fixtures.test'
import type { Session } from '#types'

const starredSession: Session = {
  id: 'starred-session',
  engine: 'claude',
  workType: 'PM',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Check the retry policy',
  preview: 'Choose a limit.',
  elapsedSeconds: 10,
  unread: true,
  task: {
    id: 'sample-task',
    number: 17,
    title: 'Improve request reliability',
    priority: 2,
  },
  repo: 'example/service',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  isToday: true,
}

const childSession: Session = {
  ...starredSession,
  id: 'child-session',
  category: 'in_progress',
  kind: null,
  title: 'Review the release notes',
  unread: false,
  isToday: false,
  ancestorSessionIds: ['starred-session'],
}

const meta = {
  component: AgentWatchNav,
  args: {
    inboxActive: true,
    paletteShortcut: {
      modifier: 'metaKey',
      label: '⌘K',
      ariaLabel: 'Command K',
    },
    inboxItemCount: 3,
    sessions: [starredSession, childSession],
    openSession: starredSession,
    folds: noNavFolds,
    onOpenInbox: () => undefined,
    onSelectSession: () => undefined,
    onOpenPalette: () => undefined,
    onNewSession: () => undefined,
  },
  decorators: [
    (StoryComponent) => (
      <div style={{ display: 'flex', width: 280, height: 844 }}>
        <StoryComponent />
      </div>
    ),
  ],
} satisfies Meta<typeof AgentWatchNav>

export default meta
type Story = StoryObj<typeof meta>

const withFullHeightPhoneDrawer = (StoryComponent: ComponentType) => (
  <div
    style={{
      display: 'flex',
      width: 320,
      height: 844,
      overflow: 'hidden',
      background: 'var(--aw-bg-app)',
    }}
  >
    <StoryComponent />
  </div>
)

export const InboxIsSelected: Story = {
  name: 'Inbox is selected and no session row is shaded',
  args: { openSession: undefined },
}

export const NothingIsSelected: Story = {
  name: 'Inbox is not selected, with the open session shaded',
  args: { inboxActive: false },
}

export const PhoneDrawerShowsActivityBeforeAnyAction: Story = {
  name: 'The phone drawer shows muted Activity before any actions run.',
  args: { isMobile: true, activityCount: 0 },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}

export const PhoneDrawerShowsFinishedActivity: Story = {
  name: 'The phone drawer shows no count when only finished actions remain.',
  args: { isMobile: true, activityCount: 3 },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}

export const PhoneDrawerShowsRunningActivity: Story = {
  name: 'The phone drawer shows one running action on Activity.',
  args: { isMobile: true, activityCount: 1, activityRunning: true },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}

export const PhoneDrawerShowsFailedActivity: Story = {
  name: 'The phone drawer shows two failed actions on Activity.',
  args: {
    isMobile: true,
    activityCount: 2,
    activityFailed: true,
  },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}
