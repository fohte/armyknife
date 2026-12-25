import '#components/command-palette.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandPaletteChip } from '#components/command-palette-chip'

const meta = {
  component: CommandPaletteChip,
  args: {
    item: {
      type: 'task',
      id: 'task:task-paper-boat',
      task: {
        id: 'task-paper-boat',
        number: 73,
        title: 'Fold a paper boat that survives a long trip down the river',
        priority: 1,
      },
      sessions: [],
    },
    onRemove: () => undefined,
  },
} satisfies Meta<typeof CommandPaletteChip>

export default meta
type Story = StoryObj<typeof meta>

export const Task: Story = {
  name: 'A picked task shows its number and title',
}

export const TaskOnAPhone: Story = {
  name: 'On a phone a long task title is cut off after the number',
  args: { mobile: true },
  // The 44px hit area of × reaches past the chip on purpose. Nothing is clipped.
  parameters: { overflowCheck: { ignoreSelectors: ['.command-palette-chip'] } },
}

export const Project: Story = {
  name: 'A picked project shows its name',
  args: {
    item: {
      type: 'project',
      id: 'project:garden',
      name: 'garden',
      sessions: [],
    },
  },
}
