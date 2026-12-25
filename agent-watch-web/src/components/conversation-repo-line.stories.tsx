import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationRepoLine } from '#components/conversation-repo-line'

const meta = {
  component: ConversationRepoLine,
  args: {
    session: {
      repo: 'example/service',
      branch: 'feature/queue-recovery',
      worktreePath: '/workspace/sample/service/.worktrees/queue-recovery',
    },
  },
} satisfies Meta<typeof ConversationRepoLine>

export default meta
type Story = StoryObj<typeof meta>

export const RepositoryAndBranch: Story = {
  name: 'The line shows the repository and its worktree branch',
}

export const RepositoryOnly: Story = {
  name: 'The line shows only the repository without a branch',
  args: { session: { repo: 'example/service' } },
}
