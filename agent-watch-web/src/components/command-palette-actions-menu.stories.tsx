import '#components/command-palette.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandPaletteActionsMenu } from '#components/command-palette-actions-menu'

const meta = {
  component: CommandPaletteActionsMenu,
  args: {
    item: {
      type: 'project',
      id: 'project:garden',
      name: 'garden',
      sessions: [],
    },
    actions: [{ id: 'destination', label: 'Show sessions' }],
    activeIndex: 0,
    copyStatus: 'idle',
    onHover: () => undefined,
    onSelect: () => undefined,
  },
  decorators: [
    (Story) => (
      <div className="command-palette">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof CommandPaletteActionsMenu>

export default meta
type Story = StoryObj<typeof meta>

export const Project: Story = {
  name: 'A project offers to show its sessions',
}
