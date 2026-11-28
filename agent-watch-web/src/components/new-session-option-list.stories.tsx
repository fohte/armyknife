import '#components/new-session-panel.css'
import '#components/new-session.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionOptionList } from '#components/new-session-option-list'
import {
  createNewSessionStoryState,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'

const selectedDirectory = exampleSessionDirectories[0] ?? null

const meta = {
  component: NewSessionOptionList,
  args: {
    activeRow: 'engine',
    id: 'new-session-options',
    isMobile: false,
    onRowChange: () => undefined,
    onStart: () => undefined,
    state: createNewSessionStoryState({ selectedDirectory }),
  },
  decorators: [
    (Story) => (
      <div style={{ height: '480px', width: '680px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof NewSessionOptionList>

export default meta
type Story = StoryObj<typeof meta>

export const EngineRows: Story = {
  name: 'The engine list highlights Claude Code',
}

export const CodexOptions: Story = {
  name: 'The Codex option list shows Codex settings',
  args: {
    activeRow: 'model',
    state: createNewSessionStoryState({
      engine: 'codex',
      selectedDirectory,
    }),
  },
}

export const IPhoneOptions: Story = {
  name: 'The iPhone option list includes settings for both engines',
  args: { isMobile: true },
}
