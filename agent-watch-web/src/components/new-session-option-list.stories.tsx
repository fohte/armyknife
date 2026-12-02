import '#components/new-session-panel.css'
import '#components/new-session.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionOptionList } from '#components/new-session-option-list'
import {
  createNewSessionStoryState,
  exampleModelOptions,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'

const selectedDirectory = exampleSessionDirectories[0] ?? null
const modelOptionsWithoutDefaults = {
  ...exampleModelOptions,
  defaultModel: null,
  defaultEffort: null,
  models: exampleModelOptions.models.map((model, index) =>
    index === 0 ? { ...model, defaultEffort: null } : model,
  ),
}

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
  name: "Codex is selected while both engines' options are listed",
  args: {
    activeRow: 'model',
    state: createNewSessionStoryState({
      engine: 'codex',
      selectedDirectory,
    }),
  },
}

export const IPhoneOptions: Story = {
  name: 'The iPhone option list hides keyboard hints for both engines',
  args: { isMobile: true },
}

export const DefaultChoices: Story = {
  name: 'The model and effort rows show Default when no listed value is the default',
  args: {
    activeRow: 'model',
    state: createNewSessionStoryState({
      selectedDirectory,
      engineOptions: {
        ...createNewSessionStoryState().engineOptions,
        claude: {
          ...createNewSessionStoryState().engineOptions.claude,
          modelOptions: modelOptionsWithoutDefaults,
          activeModelOption: modelOptionsWithoutDefaults.models[0],
        },
      },
    }),
  },
}
