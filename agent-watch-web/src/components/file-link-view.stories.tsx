import type { Meta, StoryObj } from '@storybook/react-vite'

import { FileLinkView } from '#components/file-link-view'
import { retrySource } from '#components/file-story-fixtures.test'

const meta = {
  component: FileLinkView,
  args: {
    reference: {
      text: 'src/notify/retry.ts:12-14',
      path: 'src/notify/retry.ts',
      lines: { start: 12, end: 14 },
    },
    content: { status: 'found', value: retrySource },
  },
} satisfies Meta<typeof FileLinkView>

export default meta
type Story = StoryObj<typeof meta>

export const Link: Story = {
  name: 'A path that names a file is a link with a file icon',
}

export const CardIsOpen: Story = {
  args: { open: true },
  name: 'Hovering the link shows the referenced lines in a card',
}

export const Loading: Story = {
  args: { open: true, content: { status: 'loading' } },
  name: 'The card shows that the file is still loading',
}

export const Failed: Story = {
  args: { open: true, content: { status: 'failed' } },
  name: 'The card says that the file could not be loaded',
}

export const Missing: Story = {
  args: { open: true, content: { status: 'missing' } },
  name: 'The card says that the file no longer exists',
}

export const SheetIsOpen: Story = {
  args: { open: true, sheet: true },
  name: 'On a phone the card opens in a bottom sheet',
}
