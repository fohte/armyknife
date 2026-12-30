import '#components/new-session.css'
import '#components/new-session-panel.css'

import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import type { NewSessionStartFromProps } from '#components/new-session-start-from'
import { NewSessionStartFrom } from '#components/new-session-start-from'
import type {
  StartFromBranch,
  StartFromPullRequest,
} from '#new-session-start-from-model'
import type { Session } from '#types'

const existingWorktreePullRequest: StartFromPullRequest = {
  number: 21,
  title: 'Update the sample response',
  url: 'https://github.com/example/repository/pull/21',
  branch: 'feature/sample-response',
  isDraft: false,
  updatedAt: '2026-05-05T15:00:00Z',
}

const pullRequests: StartFromPullRequest[] = [
  {
    number: 23,
    title: 'Review the sample payload',
    url: 'https://github.com/example/repository/pull/23',
    branch: 'feature/sample-payload',
    isDraft: false,
    updatedAt: '2026-05-06T11:48:00Z',
  },
  {
    number: 22,
    title: 'Add a sample validation rule',
    url: 'https://github.com/example/repository/pull/22',
    branch: 'feature/sample-validation',
    isDraft: true,
    updatedAt: '2026-05-06T09:00:00Z',
  },
  existingWorktreePullRequest,
]

const sharedBranch: StartFromBranch = {
  name: 'feature/sample-payload',
  lastCommittedAt: '2026-05-05T10:00:00Z',
  hasWorktree: true,
  sessionIds: ['session-example-one', 'session-example-two'],
}
const maintenanceBranch: StartFromBranch = {
  name: 'maintenance/sample-cleanup',
  lastCommittedAt: '2026-04-30T10:00:00Z',
  hasWorktree: true,
  sessionIds: ['session-example-three'],
}
const existingWorktreeBranch: StartFromBranch = {
  name: 'feature/sample-response',
  lastCommittedAt: '2026-05-05T15:00:00Z',
  hasWorktree: true,
  sessionIds: [],
}
const branches: StartFromBranch[] = [
  sharedBranch,
  maintenanceBranch,
  existingWorktreeBranch,
]

const sessions: Session[] = [
  {
    id: 'session-example-one',
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: 'Review the sample payload',
    preview: null,
    elapsedSeconds: 120,
    unread: false,
    task: null,
    repo: 'example/repository',
    project: 'example/repository',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'session-example-two',
    category: 'done',
    isPaused: false,
    kind: 'Stopped',
    title: 'Check the sample validation',
    preview: null,
    elapsedSeconds: 240,
    unread: false,
    task: null,
    repo: 'example/repository',
    project: 'example/repository',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'session-example-three',
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: 'Review the sample cleanup',
    preview: null,
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: 'example/repository',
    project: 'example/repository',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
]

const choice = { kind: 'no-worktree' } as const
const newWorktreeChoice = { kind: 'new-worktree' } as const
const selectedPullRequest = {
  kind: 'pull-request',
  number: 23,
  title: 'Review the sample payload',
  branch: 'feature/sample-payload',
  isDraft: false,
} as const
const selectedPullRequestWithWorktree = {
  kind: 'pull-request',
  number: 21,
  title: 'Update the sample response',
  branch: 'feature/sample-response',
  isDraft: false,
} as const
const baseArgs: NewSessionStartFromProps = {
  value: choice,
  branches,
  branchesStatus: 'loaded',
  pullRequests,
  pullRequestsStatus: 'loaded',
  sessions,
  isOpen: true,
  query: '',
  activeKey: null,
  onOpen: () => undefined,
  onClose: () => undefined,
  onQueryChange: () => undefined,
  onActiveKeyChange: () => undefined,
  onRetryPullRequests: () => undefined,
  onSelect: () => undefined,
  onOpenSession: () => undefined,
  now: new Date('2026-05-06T12:00:00Z'),
}

const desktopFrame: Decorator = (Story) => (
  <div
    className="new-session-panel"
    style={{ width: 740, height: 640, padding: '28px 24px' }}
  >
    <Story />
  </div>
)
const phoneFrame: Decorator = (Story) => (
  <div
    className="new-session-panel is-mobile"
    style={{ width: 390, height: 844, padding: '28px 16px' }}
  >
    <Story />
  </div>
)
const paletteFrame: Decorator = (Story) => (
  <div className="new-session-picker-overlay" style={{ minHeight: 520 }}>
    <div className="new-session-picker is-writing" style={{ width: 680 }}>
      <div className="new-session-panel is-palette" style={{ padding: 16 }}>
        <Story />
      </div>
    </div>
  </div>
)

const meta = {
  component: NewSessionStartFrom,
  args: baseArgs,
  decorators: [desktopFrame],
} satisfies Meta<typeof NewSessionStartFrom>

export default meta
type Story = StoryObj<typeof NewSessionStartFrom>

export const ListOpen: Story = {
  name: 'The open field lists fixed choices, pull requests, and branches',
}

export const PullRequestUrlPasted: Story = {
  name: 'Pasting a pull request URL filters to that pull request',
  args: {
    ...baseArgs,
    query: 'https://github.com/example/repository/pull/23/files',
  },
}

export const PullRequestSelected: Story = {
  name: 'The selected pull request shows its title and branch',
  args: { ...baseArgs, value: selectedPullRequest, isOpen: false },
}

export const NewWorktreeFromMainSelected: Story = {
  name: 'New worktree from main is selected',
  args: { ...baseArgs, value: newWorktreeChoice, isOpen: false },
}

export const ExistingWorktreeSelected: Story = {
  name: 'The selected pull request reuses its existing worktree',
  args: {
    ...baseArgs,
    value: selectedPullRequestWithWorktree,
    isOpen: false,
    branches: [existingWorktreeBranch],
    pullRequests: [existingWorktreePullRequest],
    sessions: [],
  },
}

export const SharedWorktreeSelected: Story = {
  name: 'The selected pull request explains that two sessions share its worktree',
  args: { ...baseArgs, value: selectedPullRequest, isOpen: false },
}

export const PullRequestsLoading: Story = {
  name: 'The branches remain visible while pull requests load',
  args: { ...baseArgs, pullRequests: [], pullRequestsStatus: 'loading' },
}

export const PullRequestsFailed: Story = {
  name: 'Pull request loading shows a retry action under its heading',
  args: { ...baseArgs, pullRequests: [], pullRequestsStatus: 'failed' },
}

export const NoMatches: Story = {
  name: 'A query without a matching pull request or branch shows no matches',
  args: { ...baseArgs, query: 'unlisted example' },
}

export const PaletteListOpen: Story = {
  name: 'The command palette shows the same open Start from list',
  decorators: [paletteFrame],
}

export const IPhoneListOpen: Story = {
  name: 'On iPhone the open field lists fixed choices, pull requests, and branches',
  args: { ...baseArgs, isMobile: true },
  decorators: [phoneFrame],
}

export const IPhonePullRequestUrlPasted: Story = {
  name: 'On iPhone a pasted pull request URL filters to that pull request',
  args: {
    ...baseArgs,
    isMobile: true,
    query: 'https://github.com/example/repository/pull/23/files',
  },
  decorators: [phoneFrame],
  parameters: {
    // A pasted URL scrolls inside the input.
    overflowCheck: { ignoreSelectors: ['.new-session-start-from-field input'] },
  },
}

export const IPhonePullRequestSelected: Story = {
  name: 'On iPhone the selected pull request shows its title and branch',
  args: {
    ...baseArgs,
    value: selectedPullRequest,
    isOpen: false,
    isMobile: true,
  },
  decorators: [phoneFrame],
}

export const IPhoneNewWorktreeFromMainSelected: Story = {
  name: 'On iPhone New worktree from main is selected',
  args: {
    ...baseArgs,
    value: newWorktreeChoice,
    isOpen: false,
    isMobile: true,
  },
  decorators: [phoneFrame],
}

export const IPhoneExistingWorktreeSelected: Story = {
  name: 'On iPhone the selected pull request reuses its existing worktree',
  args: {
    ...baseArgs,
    value: selectedPullRequestWithWorktree,
    isOpen: false,
    isMobile: true,
    branches: [existingWorktreeBranch],
    pullRequests: [existingWorktreePullRequest],
    sessions: [],
  },
  decorators: [phoneFrame],
}

export const IPhoneSharedWorktreeSelected: Story = {
  name: 'On iPhone the selected pull request shows its sharing sessions',
  args: {
    ...baseArgs,
    value: selectedPullRequest,
    isOpen: false,
    isMobile: true,
  },
  decorators: [phoneFrame],
}

export const IPhonePullRequestsLoading: Story = {
  name: 'On iPhone the branches remain visible while pull requests load',
  args: {
    ...baseArgs,
    isMobile: true,
    pullRequests: [],
    pullRequestsStatus: 'loading',
  },
  decorators: [phoneFrame],
}

export const IPhonePullRequestsFailed: Story = {
  name: 'On iPhone pull request loading shows its retry action',
  args: {
    ...baseArgs,
    isMobile: true,
    pullRequests: [],
    pullRequestsStatus: 'failed',
  },
  decorators: [phoneFrame],
}

export const IPhoneNoMatches: Story = {
  name: 'On iPhone a query without a match shows no matching rows',
  args: { ...baseArgs, isMobile: true, query: 'unlisted example' },
  decorators: [phoneFrame],
}
