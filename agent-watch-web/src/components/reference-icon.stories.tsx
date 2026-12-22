import type { Meta, StoryObj } from '@storybook/react-vite'

import { ReferenceIcon } from '#components/reference-icon'
import { sessionBubbleIcon } from '#components/session-reference-state'

const meta = {
  component: ReferenceIcon,
  args: { path: sessionBubbleIcon },
} satisfies Meta<typeof ReferenceIcon>

export default meta
type Story = StoryObj<typeof meta>

export const Labelled: Story = {
  args: { color: 'var(--aw-color-warning)', label: 'Question' },
  name: 'A labelled icon names its state in its own color',
}

export const Decorative: Story = {
  name: 'An unlabelled icon takes the color of the text around it',
}
