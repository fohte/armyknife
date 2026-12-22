import type { Meta, StoryObj } from '@storybook/react-vite'

import { RepositoryLabel } from '#components/repository-label'

const meta = {
  component: RepositoryLabel,
  args: {
    repository: 'sample-platform/request-processing-service',
  },
} satisfies Meta<typeof RepositoryLabel>

export default meta
type Story = StoryObj<typeof meta>

export const FullRepositoryPath: Story = {
  name: 'The full repository path fits on one line',
  decorators: [
    (Story) => (
      <div style={{ display: 'flex', width: '480px' }}>
        <Story />
      </div>
    ),
  ],
}

export const ShortenedOwner: Story = {
  name: 'The owner shortens before the repository name',
  decorators: [
    (Story) => (
      <div style={{ display: 'flex', width: '200px' }}>
        <Story />
      </div>
    ),
  ],
}
