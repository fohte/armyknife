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
    statusPanelOpen: false,
    backgroundTasks: [],
    openInTerminalStatus: null,
    isToday: false,
    onAction: () => Promise.resolve(true),
    onOpenInTerminal: () => undefined,
    onSelectSession: () => undefined,
    onToggleStatusPanel: () => undefined,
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
          height: context.args.isMobile ? 88 : 96,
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

export const MobileHeaderShowsTaskAndRepository: Story = {
  name: 'The mobile header shows repository and task without a parent',
  args: {
    isMobile: true,
    session: {
      ...session,
      category: 'done',
      title: 'Retry',
      repo: 'example/service',
      task: {
        id: 'sample-task-primary',
        number: 8,
        title: 'Fix',
        priority: null,
      },
      tasks: [
        {
          id: 'sample-task-primary',
          number: 8,
          title: 'Fix',
          priority: null,
        },
      ],
    },
    backgroundTasks: [
      {
        id: 'sample-background-task-a',
        description: 'Review the request flow',
        elapsedSeconds: 24,
        kind: 'subagent',
      },
      {
        id: 'sample-background-task-b',
        description: 'Check delivery tests',
        elapsedSeconds: 12,
        kind: 'background_task',
      },
    ],
    onLater: () => undefined,
    onClose: () => undefined,
  },
}

export const MobileHeaderShowsParent: Story = {
  name: 'The mobile header shows its parent above the session title',
  args: {
    isMobile: true,
    session: {
      ...session,
      parent: {
        id: 'story-parent-session',
        title: 'Coordinate queue maintenance',
      },
      branch: 'feature/queue-recovery',
      worktreePath: '/workspace/sample/project/.worktrees/queue-recovery',
    },
  },
}

export const MobileHeaderClampsLongTitleWithParent: Story = {
  name: 'The mobile header clamps a long title to two lines below its parent',
  args: {
    isMobile: true,
    session: {
      ...session,
      title:
        'Review recurring delivery failures across multiple retry stages and keep requests ordered',
      parent: {
        id: 'story-parent-session',
        title: 'Coordinate recovery work',
      },
    },
  },
}

export const MobileHeaderShowsAnUntitledParent: Story = {
  name: 'The mobile header labels an untitled parent as an untitled session',
  args: {
    isMobile: true,
    session: {
      ...session,
      parent: {
        id: 'story-parent-session',
        title: null,
      },
    },
  },
}

export const MobileHeaderShowsWorktreePath: Story = {
  name: 'The mobile header shows the worktree path after a long press',
  args: {
    isMobile: true,
    worktreePathTooltipOpen: true,
    session: {
      ...session,
      branch: 'feature/queue-recovery',
      worktreePath: '/workspace/sample/project/.worktrees/queue-recovery',
    },
  },
}

export const SessionPullRequestCanBeMerged: Story = {
  name: 'The desktop header shows its pull request button',
  args: {
    session: {
      ...session,
      pullRequest: {
        number: 42,
        state: 'Open',
        owner: 'example',
        repo: 'service',
        url: 'https://github.com/example/service/pull/42',
        ciState: 'Successful',
        isCurrentBranch: true,
        headSha: 'sample-head-sha',
      },
    },
  },
}

export const SessionPullRequestWaitsForChecks: Story = {
  name: 'The header shows that the pull request checks are still running',
  args: {
    session: {
      ...session,
      pullRequest: {
        number: 42,
        state: 'Open',
        owner: 'example',
        repo: 'service',
        ciState: 'InProgress',
        isCurrentBranch: true,
        headSha: 'sample-head-sha',
      },
    },
  },
}

export const SessionHasMultiplePullRequests: Story = {
  name: 'The header counts the other pull requests from the session',
  args: {
    session: {
      ...session,
      pullRequest: {
        number: 42,
        state: 'Open',
        owner: 'example-org',
        repo: 'example-repo',
        url: 'https://github.com/example-org/example-repo/pull/42',
        headSha: 'sample-head-sha',
      },
      pullRequests: [
        {
          number: 42,
          state: 'Open',
          owner: 'example-org',
          repo: 'example-repo',
          url: 'https://github.com/example-org/example-repo/pull/42',
          headSha: 'sample-head-sha',
        },
        {
          number: 43,
          state: 'Open',
          owner: 'example-org',
          repo: 'example-repo',
          url: 'https://github.com/example-org/example-repo/pull/43',
          headSha: 'other-head-sha',
        },
      ],
    },
  },
}

export const DesktopHeaderShowsPullRequestPopover: Story = {
  name: 'The desktop pull request button opens the pull request list',
  args: {
    pullRequestsOpen: true,
    session: {
      ...session,
      title: 'Show delivery status in the session header',
      pullRequest: {
        number: 42,
        state: 'Open',
        owner: 'example-org',
        repo: 'example-repo',
        title: 'Show delivery status in the session header',
        url: 'https://github.com/example-org/example-repo/pull/42',
        ciState: 'InProgress',
        isCurrentBranch: true,
        headSha: 'fixture-head-sha',
      },
      pullRequests: [
        {
          number: 42,
          state: 'Open',
          owner: 'example-org',
          repo: 'example-repo',
          title: 'Show delivery status in the session header',
          url: 'https://github.com/example-org/example-repo/pull/42',
          ciState: 'InProgress',
          isCurrentBranch: true,
          headSha: 'fixture-head-sha',
        },
        {
          number: 43,
          state: 'Open',
          owner: 'example-org',
          repo: 'example-infra',
          title: 'Add delivery retry settings',
          url: 'https://github.com/example-org/example-infra/pull/43',
          ciState: 'Successful',
          isCurrentBranch: false,
          headSha: 'fixture-other-sha',
        },
      ],
    },
  },
}

export const PhoneTitleFitsOnOneLine: Story = {
  name: 'The phone header shows a short title on one line',
  args: {
    isMobile: true,
    isToday: true,
    session: { ...phoneSession, title: '通知の再送処理を見直す' },
  },
}

export const PhoneTitleTruncatesAfterTwoLines: Story = {
  name: 'The phone header truncates a long title after two lines',
  args: {
    isMobile: true,
    isToday: true,
    session: { ...phoneSession },
  },
}

export const PhoneHeaderShowsNoPullRequests: Story = {
  name: 'The phone header has no pull request status badge',
  args: {
    isMobile: true,
    isToday: true,
    session: {
      ...phoneSession,
      vibeMode: {
        mode: 'inherited',
        ancestorSessionId: 'sample-parent-session',
      },
      pullRequest: null,
      pullRequests: [],
    },
  },
}

export const PhoneHeaderShowsPullRequestStatus: Story = {
  name: 'The phone header shows pull request count and CI status',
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

export const PhoneHeaderShowsTheSelectedDesignState: Story = {
  name: 'The phone header shows a long title, failed Activity, and three pull requests',
  args: {
    isMobile: true,
    isToday: true,
    activityFailed: true,
    session: {
      ...phoneSession,
    },
  },
}
