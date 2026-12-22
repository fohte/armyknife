import type { Meta, StoryObj } from '@storybook/react-vite'

import type { SessionStatusPanelTab } from '#components/session-status-panel'
import { SessionStatusPanel } from '#components/session-status-panel'

const runningTab: SessionStatusPanelTab = {
  id: 'running',
  label: 'Running',
  count: 2,
  content: <div className="session-status-preview">Two active tasks</div>,
}
const tasksTab: SessionStatusPanelTab = {
  id: 'tasks',
  label: 'Tasks',
  count: 3,
  showCount: true,
  content: <div className="session-status-preview">Three linked tasks</div>,
}
const treeTab: SessionStatusPanelTab = {
  id: 'tree',
  label: 'Tree',
  count: 1,
  showCount: true,
  countTone: 'warning',
  content: (
    <div className="session-status-preview">One child needs attention</div>
  ),
}
const desktopTabs = [runningTab, tasksTab, treeTab]

const phoneTabs: readonly SessionStatusPanelTab[] = [
  runningTab,
  {
    id: 'pull-requests',
    label: 'PRs',
    count: 2,
    showCount: true,
    content: (
      <div className="session-status-preview">Two open pull requests</div>
    ),
  },
  tasksTab,
  treeTab,
]

const meta = {
  title: 'Session/StatusPanel',
  component: SessionStatusPanel,
  args: {
    tabs: desktopTabs,
    activeTabId: 'running',
    onTabChange: () => undefined,
    onClose: () => undefined,
  },
} satisfies Meta<typeof SessionStatusPanel>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopShowsRunning: Story = {
  name: 'the desktop status panel shows running tasks',
  decorators: [
    (Story) => (
      <div style={{ width: '360px', height: '760px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
}

export const DesktopShowsTheTree: Story = {
  name: 'the desktop status panel shows the session tree',
  args: { activeTabId: 'tree' },
  decorators: [
    (Story) => (
      <div style={{ width: '360px', height: '760px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
}

export const PhoneShowsPullRequests: Story = {
  name: 'the phone status panel shows pull requests',
  args: {
    tabs: phoneTabs,
    activeTabId: 'pull-requests',
    size: 'phone',
    sessionTitle: 'Example session',
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px', height: '844px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
}
