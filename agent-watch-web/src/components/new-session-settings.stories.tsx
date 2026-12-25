import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionSettings } from '#components/new-session-settings'
import { createNewSessionStoryState } from '#new-session-story-fixtures.test'

const state = createNewSessionStoryState()

const meta = {
  component: NewSessionSettings,
  args: {
    state,
    isMobile: false,
    disabled: false,
    openSetting: null,
    onOpenSettingChange: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ display: 'flex', gap: 8, paddingBottom: 200 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof NewSessionSettings>

export default meta
type Story = StoryObj<typeof meta>

export const Selected: Story = {
  name: 'Engine, Model and Effort show their selected values',
}

export const EffortListIsOpen: Story = {
  name: 'The Effort list is open with a check on the default level',
  args: { openSetting: 'effort' },
}

export const Disabled: Story = {
  name: 'The settings are dimmed while a session starts',
  args: { disabled: true },
}

export const Native: Story = {
  name: 'On iPhone each setting is a native select',
  args: { isMobile: true },
}
