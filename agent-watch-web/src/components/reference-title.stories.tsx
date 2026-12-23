import type { Meta, StoryObj } from '@storybook/react-vite'

import { ReferenceTitle } from '#components/reference-title'

const meta = {
  component: ReferenceTitle,
  args: {
    children:
      'Raise the limit of `retry()` in https://github.com/sample-org/example-service/pull/2061, or split it into tq-2048',
  },
} satisfies Meta<typeof ReferenceTitle>

export default meta
type Story = StoryObj<typeof meta>

export const CodeAndReferences: Story = {
  name: 'Code has a background and references are only their IDs',
}

export const OrdinaryLinks: Story = {
  args: {
    children:
      'Follow [the guide](https://example.test/guide) before [the retry change](https://github.com/sample-org/example-service/pull/2061)',
  },
  name: 'A link is its label, followed by the ID of an issue or pull request',
}

export const SessionIdAndPath: Story = {
  args: {
    children:
      'Ask 33333333-3333-4333-8333-333333333333 about `src/notify/retry.ts:12`',
  },
  name: 'A session ID is shortened and a file path stays as code',
}
