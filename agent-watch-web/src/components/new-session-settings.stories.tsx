import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionSettings } from '#components/new-session-settings'
import type { SessionModelOptions } from '#new-session-api'
import { defaultEffortModelOption } from '#new-session-selection'
import {
  createNewSessionStoryState,
  exampleModelOptions,
} from '#new-session-story-fixtures.test'

const state = createNewSessionStoryState()

function stateWithDefaults(
  defaultModel: string | null,
  defaultEffort: string | null,
) {
  const modelOptions: SessionModelOptions = {
    ...exampleModelOptions,
    defaultModel,
    defaultEffort,
  }
  return createNewSessionStoryState({
    engineOptions: {
      ...state.engineOptions,
      claude: {
        ...state.engineOptions.claude,
        modelOptions,
        activeModelOption: defaultEffortModelOption(modelOptions),
      },
    },
  })
}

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
  name: 'Model and Effort mark their defaults with (default)',
}

export const UnlistedDefaultModel: Story = {
  name: 'The Model list adds a default model that it does not include',
  args: {
    state: stateWithDefaults('fixture-model-nova', 'high'),
    openSetting: 'model',
  },
}

export const UnknownDefaults: Story = {
  name: 'Unknown default model and effort show as Default',
  args: { state: stateWithDefaults(null, null) },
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
