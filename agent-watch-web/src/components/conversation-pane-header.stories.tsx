import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationPaneHeader } from '#components/conversation-pane-header'
import type { PullRequest, Session, SessionActions } from '#types'

const phoneTopbarCurrentPullRequest: PullRequest = {
  number: 2050,
  state: 'Open',
  owner: 'example',
  repo: 'service',
  title: '再送処理を retry() にまとめる',
  url: 'https://github.com/example/service/pull/2050',
  headSha: 'sample-phone-pr-head-sha',
  ciState: 'InProgress',
  isCurrentBranch: true,
}

const phoneTopbarPullRequests: PullRequest[] = [
  phoneTopbarCurrentPullRequest,
  {
    number: 64,
    state: 'Open',
    owner: 'example',
    repo: 'infra',
    title: '再送キューの上限を設定に出す',
    url: 'https://github.com/example/infra/pull/64',
    headSha: 'sample-phone-pr-head-sha-2',
    ciState: 'Successful',
    isCurrentBranch: false,
  },
  {
    number: 2041,
    state: 'Merged',
    owner: 'example',
    repo: 'service',
    title: '再送のログを整える',
    url: 'https://github.com/example/service/pull/2041',
    headSha: 'sample-phone-pr-head-sha-3',
    ciState: 'Successful',
    isCurrentBranch: false,
  },
]

const session: Session = {
  id: 'sample-session',
  engine: 'claude',
  category: 'needs_action',
  isPaused: false,
  kind: 'Message',
  title: 'Review the request retry flow',
  preview: null,
  elapsedSeconds: 18,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const phoneSession: Session = {
  ...session,
  vibeMode: { mode: 'enabled' },
  title: '通知の再送処理を見直して上限を設定ファイルに出す',
  task: {
    id: 'sample-task-phone-topbar',
    number: 2048,
    title: '通知の信頼性を上げる',
    priority: null,
  },
  tasks: [
    {
      id: 'sample-task-phone-topbar',
      number: 2048,
      title: '通知の信頼性を上げる',
      priority: null,
    },
  ],
  pullRequest: phoneTopbarCurrentPullRequest,
  pullRequests: phoneTopbarPullRequests,
}

const actions: SessionActions = {
  message: true,
  answerQuestion: false,
  permission: { approve: false, reject: false },
  interrupt: false,
  openInTerminal: true,
  rewind: false,
}

const meta = {
  component: ConversationPaneHeader,
  parameters: { layout: 'fullscreen' },
  args: {
    session,
    actions,
    isMobile: false,
    sessionInfoOpen: false,
    openInTerminalStatus: null,
    isToday: false,
    onAction: () => Promise.resolve(true),
    onOpenInTerminal: () => undefined,
    onSelectSession: () => undefined,
    onToggleSessionInfo: () => undefined,
    onToggleToday: () => undefined,
    onClose: () => undefined,
  },
  decorators: [
    (Story, context) => (
      <div
        className="conversation-pane"
        data-mobile={context.args.isMobile}
        style={{
          width: context.args.isMobile ? 390 : undefined,
          height: context.args.isMobile ? 48 : 96,
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof ConversationPaneHeader>

export default meta
type Story = StoryObj<typeof meta>

export const SessionContextAndActionsAreVisible: Story = {
  name: 'The desktop header has no parent or worktree branch',
}

export const DesktopHeaderShowsParentAndBranch: Story = {
  name: 'The desktop header shows its parent and worktree branch',
  args: {
    session: {
      ...session,
      task: {
        id: 'story-desktop-task',
        number: 2048,
        title: 'Improve request reliability across delivery paths',
        priority: 1,
      },
      tasks: [
        {
          id: 'story-desktop-task',
          number: 2048,
          title: 'Improve request reliability across delivery paths',
          priority: 1,
        },
      ],
      parent: {
        id: 'story-parent-session',
        title: 'Coordinate queue maintenance',
      },
      branch: 'feature/queue-recovery',
      worktreePath: '/workspace/sample/project/.worktrees/queue-recovery',
    },
  },
}

export const DesktopHeaderAt480Pixels: Story = {
  name: 'The desktop header truncates labels but preserves the task reference',
  args: {
    actions: { ...actions, openInTerminal: false },
    session: {
      ...session,
      title: 'Review the retry flow',
      task: {
        id: 'story-narrow-task',
        number: 2048,
        title: 'Keep retry handling clear across every delivery path',
        priority: 1,
      },
      tasks: [
        {
          id: 'story-narrow-task',
          number: 2048,
          title: 'Keep retry handling clear across every delivery path',
          priority: 1,
        },
      ],
      repo: 'example/service',
      parent: {
        id: 'story-long-parent',
        title: 'Coordinate delivery across dependent services and workflows',
      },
      branch: 'feature/preserve-task-reference-before-branch-tail',
    },
  },
  decorators: [
    (Story) => (
      <div className="conversation-pane" style={{ width: 480, height: 96 }}>
        <Story />
      </div>
    ),
  ],
}

export const DesktopHeaderShowsTheWorktreePath: Story = {
  name: 'The desktop header shows the worktree path tooltip',
  args: {
    worktreePathTooltipOpen: true,
    session: {
      ...session,
      branch: 'feature/queue-recovery',
      worktreePath: '/workspace/sample/project/.worktrees/queue-recovery',
    },
  },
}

export const EditingTheSessionTitle: Story = {
  name: 'The header edits the session title',
  args: {
    titleEditing: true,
  },
}

export const EditingTheSessionTitleOnMobile: Story = {
  name: 'The mobile header edits the session title',
  args: {
    isMobile: true,
    titleEditing: true,
    session: { ...session, title: 'Edit' },
  },
}

export const UnlistedSession: Story = {
  name: 'The desktop header of an unlisted session has the Work type menu but no Star, Vibe mode, or Close',
  args: {
    onSelectWorkType: () => undefined,
    session: {
      ...session,
      category: 'done',
      isUnlisted: true,
      vibeMode: { mode: 'enabled' },
    },
  },
}

export const UnlistedSessionOnPhone: Story = {
  name: 'The phone menu of an unlisted session offers Work type, title, and ID actions',
  args: {
    onSelectWorkType: () => undefined,
    isMobile: true,
    isToday: true,
    mobileActionsMenuOpen: true,
    session: {
      ...session,
      category: 'done',
      isUnlisted: true,
      vibeMode: { mode: 'enabled' },
    },
  },
}

export const PhoneHeaderShowsOnlyTheTitle: Story = {
  name: 'The phone header leaves the parent, branch, and task out of its one row',
  args: {
    isMobile: true,
    session: {
      ...session,
      title: '通知の再送処理を見直す',
      branch: 'fix-retry-limit',
      parent: { id: 'story-parent-session', title: '通知まわりの改修' },
    },
  },
}

export const PhoneHeaderShowsStarredAndVibe: Story = {
  name: 'The phone header puts the Star before the title and the vibe mark after it',
  args: {
    isMobile: true,
    isToday: true,
    session: { ...phoneSession, title: '通知の再送処理を見直す' },
  },
}

export const PhoneTitleTruncates: Story = {
  name: 'The phone header truncates a long title on one line',
  args: {
    isMobile: true,
    isToday: true,
    session: phoneSession,
  },
}

export const PhoneNavigationShowsActivityFailure: Story = {
  name: 'The phone navigation button marks failed Activity actions',
  args: {
    isMobile: true,
    isToday: true,
    activityFailed: true,
    session: phoneSession,
  },
}

export const PhoneNavigationShowsStarredReply: Story = {
  name: 'The phone navigation button marks an unopened starred reply',
  args: {
    isMobile: true,
    isToday: true,
    starredSessionReplied: true,
    session: phoneSession,
  },
}
