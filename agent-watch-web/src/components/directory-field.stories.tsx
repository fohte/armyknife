import '#components/new-session-panel.css'
import '#components/new-session.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { DirectoryField } from '#components/directory-field'
import {
  createNewSessionStoryState,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'

const meta = {
  component: DirectoryField,
  args: {
    state: createNewSessionStoryState(),
    directory: exampleSessionDirectories[0] ?? {
      path: '/Users/example/work/service',
      source: 'recent',
    },
    open: false,
    now: new Date('2026-05-06T12:00:00Z'),
    onOpenChange: () => undefined,
    onSelect: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        className="new-session-panel is-pane"
        style={{ position: 'relative', width: 480, height: 520 }}
      >
        <div className="new-session-panel-body">
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof DirectoryField>

export default meta
type Story = StoryObj<typeof meta>

export const Closed: Story = {
  name: 'The field shows the last two levels of the chosen directory',
}

export const Disabled: Story = {
  name: 'The field is dimmed while the session cannot be changed',
  args: { disabled: true },
}

export const Changing: Story = {
  name: 'The open field shows an empty search over the candidates',
  args: { open: true },
}
