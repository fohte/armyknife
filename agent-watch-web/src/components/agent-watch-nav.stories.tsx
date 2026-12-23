import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { AgentWatchNav } from '#components/agent-watch-nav'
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
    activeView: 'inbox',
    paletteShortcut: {
      modifier: 'metaKey',
      label: '⌘K',
      ariaLabel: 'Command K',
    },
    needsActionCount: 3,
    savedViews: [],
    selectedSavedViewId: null,
    sessions: [starredSession, childSession],
    openSession: starredSession,
    folds: {
      collapsedRepositories: new Set<string>(),
      collapsedParents: new Set<string>(),
      expandedMores: new Set<string>(),
      toggleRepository: () => undefined,
      toggleParent: () => undefined,
      toggleMore: () => undefined,
    },
    onViewChange: () => undefined,
    onSelectSavedView: () => undefined,
    onDeleteSavedView: () => undefined,
    onSelectSession: () => undefined,
    onOpenPalette: () => undefined,
    onNewSession: () => undefined,
    inboxCollapsed: false,
    onToggleInbox: () => undefined,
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
  name: 'Inbox is selected above the sessions, with the open one shaded',
}

export const BoardIsSelected: Story = {
  name: 'Board is selected and no session row is shaded',
  args: { activeView: 'board', openSession: undefined },
}

export const PhoneDrawerShowsActivityBeforeAnyAction: Story = {
  name: 'The phone drawer shows muted Activity before any actions run.',
  args: { isMobile: true, activityCount: 0 },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}

export const PhoneDrawerShowsRecentActivity: Story = {
  name: 'The phone drawer shows the count of recent results.',
  args: { isMobile: true, activityCount: 3 },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}

export const PhoneDrawerShowsRunningActivity: Story = {
  name: 'The phone drawer marks Activity while an action is running.',
  args: { isMobile: true, activityCount: 1, activityRunning: true },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}

export const PhoneDrawerShowsFailedActivity: Story = {
  name: 'The phone drawer marks only Activity after a failure.',
  args: {
    isMobile: true,
    activityCount: 2,
    activityFailed: true,
  },
  parameters: { layout: 'fullscreen' },
  decorators: [withFullHeightPhoneDrawer],
}

export const InboxIsCollapsed: Story = {
  name: 'The Inbox toggle is highlighted while the Inbox is collapsed',
  args: { inboxCollapsed: true },
}

export const SavedViewsShowCountsAndStatusColors: Story = {
  name: 'Saved views scroll above Starred with their counts in status colors',
  args: {
    savedViews: [
      {
        id: 'reviews',
        name: 'Sample reviews',
        query: 'project:sample-project kind:review',
        count: 3,
        countTone: 'needs-action',
      },
      {
        id: 'errors',
        name: 'Errors',
        query: 'kind:error',
        count: 1,
        countTone: 'error',
      },
    ],
  },
}

export const AViewIsSelected: Story = {
  name: 'The selected saved view is highlighted in the navigation',
  args: {
    savedViews: [
      {
        id: 'reviews',
        name: 'Sample reviews',
        query: 'project:sample-project kind:review',
        count: 3,
        countTone: 'needs-action',
      },
    ],
    selectedSavedViewId: 'reviews',
  },
}
