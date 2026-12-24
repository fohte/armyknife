import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionInfoEdge } from '#components/session-info-edge'

const meta = {
  component: SessionInfoEdge,
  args: {
    docked: false,
    pinnable: true,
    hover: true,
    onPinnedChange: () => undefined,
    onWidthChange: () => undefined,
    onDraggingChange: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        style={{
          position: 'relative',
          width: 80,
          height: 160,
          marginLeft: 260,
          borderLeft: '1px solid var(--aw-border)',
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionInfoEdge>

export default meta
type Story = StoryObj<typeof meta>

export const Overlaid: Story = {
  name: 'The hovered line of an overlaid column offers to keep it open',
}

export const Docked: Story = {
  name: 'The hovered line of a pinned column offers to hide it',
  args: { docked: true },
}

export const ResizeOnly: Story = {
  name: 'The hovered line in a narrow window only offers to resize',
  args: { pinnable: false },
}
