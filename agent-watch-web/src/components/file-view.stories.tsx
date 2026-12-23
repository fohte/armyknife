import type { Meta, StoryObj } from '@storybook/react-vite'

import { retrySource } from '#components/file-story-fixtures.test'
import { FileView } from '#components/file-view'

const reference = {
  text: 'src/notify/retry.ts:12-14',
  path: 'src/notify/retry.ts',
  lines: { start: 12, end: 14 },
}

const meta = {
  component: FileView,
  args: {
    form: 'inline',
    reference,
    content: { status: 'found', value: retrySource },
    onClose: () => undefined,
    onOpenWhole: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ maxWidth: '720px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof FileView>

export default meta
type Story = StoryObj<typeof meta>

export const Excerpt: Story = {
  name: 'The excerpt shows the referenced lines and three around them',
}

export const NoLine: Story = {
  args: { reference: { ...reference, lines: null } },
  name: 'Without a referenced line the excerpt shows the first lines',
}

export const LongRange: Story = {
  args: { reference: { ...reference, lines: { start: 8, end: 34 } } },
  name: 'More than twenty lines scroll inside the excerpt',
}

export const PastTheEnd: Story = {
  args: { reference: { ...reference, lines: { start: 400, end: 402 } } },
  name: 'A line past the end of the file shows its last lines unmarked',
}

export const Missing: Story = {
  args: { content: { status: 'missing' } },
  name: 'The excerpt says that the file no longer exists',
}

export const Loading: Story = {
  args: { content: { status: 'loading' } },
  name: 'Until the content arrives gray lines stand in for the excerpt',
}

export const Failed: Story = {
  args: { content: { status: 'failed' } },
  name: 'The excerpt says that the file could not be loaded',
}

export const Phone: Story = {
  args: { mobile: true },
  parameters: {
    viewport: { defaultViewport: 'mobile1' },
    // Long lines scroll sideways.
    overflowCheck: { ignoreSelectors: ['.file-view-body'] },
  },
  name: 'On a phone the header is taller and the line label shorter',
}
