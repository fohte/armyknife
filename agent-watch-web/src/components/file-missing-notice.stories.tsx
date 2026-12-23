import type { Meta, StoryObj } from '@storybook/react-vite'

import { FileMissingNotice } from '#components/file-missing-notice'

const meta = {
  component: FileMissingNotice,
  args: { className: 'file-view-message' },
} satisfies Meta<typeof FileMissingNotice>

export default meta
type Story = StoryObj<typeof meta>

export const Missing: Story = {
  name: 'The notice says that the file no longer exists',
}
