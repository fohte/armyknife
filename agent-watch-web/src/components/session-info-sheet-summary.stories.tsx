import type { Meta, StoryObj } from '@storybook/react-vite'

import type { SessionUsage } from '#agent-usage'
import { SessionInfoSheetSummary } from '#components/session-info-sheet-summary'

const usage: SessionUsage = {
  sessionId: 'sample-session',
  engine: 'claude',
  model: 'Sample 1.0',
  effort: 'medium',
  context: {
    usedTokens: 84_300,
    windowTokens: 200_000,
    usedPercentage: 42,
  },
  rateLimits: { fiveHour: null, sevenDay: null },
  version: '2.4.0',
  observedAt: '2026-12-01T10:42:00.000Z',
}

const session = {
  parent: { id: 'sample-parent', title: 'Coordinate queue maintenance' },
  repo: 'example/service',
  branch: 'feature/queue-recovery',
  worktreePath: '/workspace/sample/service/.worktrees/queue-recovery',
}

const meta = {
  component: SessionInfoSheetSummary,
  args: { session, usage, onSelectSession: () => undefined },
  decorators: [
    (Story) => (
      <div style={{ width: 390 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionInfoSheetSummary>

export default meta
type Story = StoryObj<typeof meta>

export const AllItems: Story = {
  name: 'The sheet summary shows the parent, branch, model, and usage',
}

export const NoParent: Story = {
  name: 'The sheet summary has no parent row without a parent',
  args: { session: { ...session, parent: null } },
}

export const NoBranch: Story = {
  name: 'The sheet summary shows only the repository without a branch',
  args: { session: { parent: session.parent, repo: session.repo } },
}

export const LongNames: Story = {
  name: 'The sheet summary cuts a long branch name beside a long repository name',
  args: {
    session: {
      ...session,
      repo: 'example-organization/long-running-notification-service',
      branch: 'feature/rebuild-delivery-retry-scheduling-across-regions',
    },
  },
}

export const NoUsage: Story = {
  name: 'The sheet summary ends at the repository without usage',
  args: { usage: null },
}

export const PartialUsage: Story = {
  name: 'The sheet summary leaves out an unknown model, effort, and context',
  args: { usage: { ...usage, model: null, effort: null, context: null } },
}

export const WorktreePath: Story = {
  name: 'The sheet summary shows the worktree path after a long press',
  args: { worktreePathTooltipOpen: true },
}
