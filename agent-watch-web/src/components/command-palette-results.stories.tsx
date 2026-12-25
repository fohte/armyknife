import '#components/command-palette.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandPaletteResults } from '#components/command-palette-results'

const meta = {
  component: CommandPaletteResults,
  args: {
    groups: [
      {
        heading: 'PROJECTS',
        items: [
          {
            type: 'project',
            id: 'project:garden',
            name: 'garden',
            sessions: [],
          },
        ],
      },
    ],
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
} satisfies Meta<typeof CommandPaletteResults>

export default meta
type Story = StoryObj<typeof meta>

export const Project: Story = {
  name: 'A project row has nothing at its right end',
}

export const NoResults: Story = {
  name: 'No matching rows says so',
  args: { groups: [] },
}
