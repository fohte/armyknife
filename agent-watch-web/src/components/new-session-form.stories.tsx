import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionForm } from '#components/new-session-form'
import {
  createNewSessionStoryState,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'

const meta = {
  component: NewSessionForm,
  args: {
    state: createNewSessionStoryState(),
    now: new Date('2026-05-06T12:00:00Z'),
    onClose: () => undefined,
    onStart: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '100%', height: '700px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof NewSessionForm>

export default meta
type Story = StoryObj<typeof meta>

export const DraggingAFileOverTheNewSessionScreen: Story = {
  name: 'Dragging a file over the + screen shows the drop overlay',
  args: { fileDropActive: true },
}

export const DraggingAFileOverTheForm: Story = {
  name: 'Dragging a file over the + screen form shows the drop overlay',
  args: {
    fileDropActive: true,
    state: createNewSessionStoryState({
      selectedDirectory: exampleSessionDirectories[0] ?? null,
    }),
  },
}

export const NewSessionTitleAndDirectoryList: Story = {
  name: 'The + screen shows the New session title above the directory list with Choose hints',
  args: {
    state: createNewSessionStoryState({
      selectedDirectory: null,
      isLoadingDirectories: false,
      directories: exampleSessionDirectories,
    }),
  },
}

export const RestoredDraft: Story = {
  name: 'A restored draft shows the Restored notice under the input on the + screen',
  args: {
    state: createNewSessionStoryState({
      selectedDirectory: exampleSessionDirectories[0] ?? null,
      initialMessage: 'Resume the unfinished setup.',
      restoredAt: '2026-05-06T12:03:00Z',
    }),
  },
}

export const SessionIsStarting: Story = {
  name: 'The + screen shows the starting view while a session starts',
  args: {
    pendingLaunch: {
      request: {
        directory: exampleSessionDirectories[0]?.path ?? '',
        engine: 'claude',
        worktree: false,
        initialMessage: 'Add a setting for retaining application logs.',
      },
      startedAt: new Date('2026-05-06T12:03:00Z').getTime(),
    },
    state: createNewSessionStoryState({
      selectedDirectory: exampleSessionDirectories[0] ?? null,
      initialMessage: 'Add a setting for retaining application logs.',
    }),
  },
}

export const IPhoneHeader: Story = {
  name: 'On iPhone the header has Back and the update notice sits under it',
  args: {
    isMobile: true,
    mobileUpdateNotice: (
      <div className="mobile-update-notice">Update available</div>
    ),
  },
  decorators: [
    (Story) => (
      <div
        className="agent-watch-shell"
        data-layout="mobile"
        data-mobile-screen="conversation"
        style={{ width: 390, height: 844 }}
      >
        <Story />
      </div>
    ),
  ],
}
