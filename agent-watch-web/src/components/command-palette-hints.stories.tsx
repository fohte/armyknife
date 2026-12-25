import '#components/command-palette.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandPaletteHints } from '#components/command-palette-hints'

const meta = {
  component: CommandPaletteHints,
  args: { modifierLabel: '⌘' },
  decorators: [
    (Story) => (
      <div className="command-palette">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof CommandPaletteHints>

export default meta
type Story = StoryObj<typeof meta>

export const Session: Story = {
  name: 'A selected session can be opened here or beside',
  args: { selectedType: 'session' },
}

export const Task: Story = {
  name: 'A selected task shows its sessions or opens in tq',
  args: { selectedType: 'task' },
}

export const Command: Story = {
  name: 'A selected command runs',
  args: { selectedType: 'command' },
}

export const NoRows: Story = {
  name: 'With no rows only the scope key is offered',
}

export const InsideAPickedRow: Story = {
  name: 'Inside a picked task Backspace goes back and the prefixes are hidden',
  args: { selectedType: 'session', picked: true },
}

export const ActionsMenu: Story = {
  name: 'The actions menu offers run and back beside the prefixes',
  args: { actionsOpen: true },
}

export const ActionsMenuInsideAPickedRow: Story = {
  name: 'The actions menu inside a picked row hides the prefixes',
  args: { actionsOpen: true, picked: true },
}
