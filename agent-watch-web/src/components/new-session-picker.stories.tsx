import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionPicker } from '#components/new-session-picker'
import {
  createNewSessionStoryState,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'

const meta = {
  component: NewSessionPicker,
  args: {
    state: createNewSessionStoryState({
      selectedDirectory: exampleSessionDirectories[0] ?? null,
    }),
    onOpenForm: () => undefined,
    onClose: () => undefined,
    onStart: () => undefined,
    now: new Date('2026-05-06T12:00:00Z'),
  },
  decorators: [
    (Story) => (
      <div style={{ height: '700px', width: '680px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof NewSessionPicker>

export default meta
type Story = StoryObj<typeof meta>

export const PaletteDialog: Story = {
  name: 'The palette frames the new session panel in a dialog',
}

export const FileDrop: Story = {
  name: 'The palette dialog shows where dragged images will go over the form',
  args: { fileDropActive: true },
}

export const FileDropWhileSearching: Story = {
  name: 'The palette dialog shows where dragged images will go over the directory search',
  args: {
    fileDropActive: true,
    state: createNewSessionStoryState({ selectedDirectory: null }),
  },
}
