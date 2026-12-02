import '#components/conversation-pane-view.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { BranchLabel } from '#components/repository-label'
import { WorktreePathTooltip } from '#components/worktree-path-tooltip'

const meta = {
  component: WorktreePathTooltip,
  args: {
    path: '/workspace/sample/project/.worktrees/queue-recovery',
    repository: 'example/project',
    branch: 'feature/queue-recovery',
    children: <BranchLabel branch="feature/queue-recovery" title={null} />,
  },
  decorators: [
    (Story) => (
      <div className="conversation-pane" style={{ width: 520, padding: 28 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof WorktreePathTooltip>

export default meta
type Story = StoryObj<typeof meta>

export const TheWorktreePathIsVisible: Story = {
  name: 'The worktree path tooltip is open',
  args: { open: true },
}
