import type { Meta, StoryObj } from '@storybook/react-vite'

import { FileOverlay } from '#components/file-overlay'
import {
  retryDocument,
  retrySource,
} from '#components/file-story-fixtures.test'

const reference = {
  text: 'src/notify/retry.ts:12-14',
  path: 'src/notify/retry.ts',
  lines: { start: 12, end: 14 },
}

const meta = {
  component: FileOverlay,
  args: {
    reference,
    content: { status: 'found', value: retrySource },
    onClose: () => undefined,
  },
} satisfies Meta<typeof FileOverlay>

export default meta
type Story = StoryObj<typeof meta>

export const WholeFile: Story = {
  name: 'The whole file opens over the page at the referenced lines',
}

export const AwayFromTheLines: Story = {
  args: {
    content: { status: 'found', value: retrySource.repeat(4) },
    defaultScroll: 'end',
  },
  name: 'Away from the referenced lines a button leads back to them',
}

export const Markdown: Story = {
  args: {
    reference: {
      text: 'docs/notify.md:7',
      path: 'docs/notify.md',
      lines: { start: 7, end: 7 },
    },
    content: { status: 'found', value: retryDocument },
  },
  name: 'A Markdown file opens as a preview with the referenced block marked',
}

export const Phone: Story = {
  args: { mobile: true },
  parameters: { viewport: { defaultViewport: 'mobile1' } },
  name: 'On a phone the whole file rises from the bottom',
}
