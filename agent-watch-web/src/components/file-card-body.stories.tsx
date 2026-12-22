import type { Meta, StoryObj } from '@storybook/react-vite'

import { FileCardBody } from '#components/file-card-body'
import { retrySource } from '#components/file-story-fixtures.test'
import { ReferenceCard } from '#components/reference-card'
import { sessionBubbleIcon } from '#components/session-reference-state'

const meta = {
  component: FileCardBody,
  args: { content: retrySource, lines: { start: 12, end: 14 } },
  render: (args) => (
    <ReferenceCard
      content={{
        icon: sessionBubbleIcon,
        reference: 'src/notify/retry.ts:12-14',
        body: <FileCardBody {...args} />,
        hint: 'Click to read the file',
        actionLabel: 'Read the file',
      }}
    />
  ),
} satisfies Meta<typeof FileCardBody>

export default meta
type Story = StoryObj<typeof meta>

export const Lines: Story = {
  name: 'The card shows the referenced lines and two around them',
}

export const NoLine: Story = {
  args: { lines: null },
  name: 'Without a referenced line the card shows the first lines',
}

export const PastTheEnd: Story = {
  args: { lines: { start: 400, end: 402 } },
  name: 'A line past the end of the file shows its last lines unmarked',
}
