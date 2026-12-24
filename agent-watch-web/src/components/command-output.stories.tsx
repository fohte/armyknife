import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandOutput } from '#components/command-output'
import { sampleCommandOutput } from '#components/command-output-fixtures.test'

const meta = {
  component: CommandOutput,
  args: { output: sampleCommandOutput },
  decorators: [
    (Story) => (
      <div
        style={{ maxWidth: '640px', padding: '24px', background: '#0a0a0a' }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof CommandOutput>

export default meta
type Story = StoryObj<typeof meta>

export const LongOutput: Story = {
  name: 'Long output scrolls and shows its end',
}

export const ShortOutput: Story = {
  name: 'Short output takes only its own height',
  args: { output: 'Installing packages\n' },
}

export const LongLine: Story = {
  name: 'A long line wraps',
  args: {
    output: `GET https://api.example.invalid/v1/previews/${'segment-'.repeat(24)}end 200\n`,
  },
}
