import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { NewSessionPanel } from '#components/new-session-panel'
import {
  createNewSessionStoryState,
  exampleModelOptions,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'

const selectedDirectory = exampleSessionDirectories[0]
type NewSessionPanelStoryArgs = Parameters<typeof NewSessionPanel>[0]
const paletteArgs = {
  place: 'palette',
  state: createNewSessionStoryState(),
  now: new Date('2026-05-06T12:00:00Z'),
  onOpenForm: () => undefined,
  onClose: () => undefined,
  onStart: () => undefined,
} satisfies NewSessionPanelStoryArgs
const paneArgs = {
  place: 'pane',
  state: createNewSessionStoryState(),
  now: new Date('2026-05-06T12:00:00Z'),
  onClose: () => undefined,
  onStart: () => undefined,
} satisfies NewSessionPanelStoryArgs
const iPhoneLayoutDecorator: Decorator = (Story) => (
  <div className="story-mobile-layout" style={{ width: 390, height: 844 }}>
    <Story />
  </div>
)

const meta = {
  component: NewSessionPanel,
  args: paletteArgs,
  decorators: [
    (Story) => (
      <div style={{ width: 'min(680px, 100%)', height: 'min(580px, 80vh)' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<NewSessionPanelStoryArgs>

export default meta
type Story = StoryObj<NewSessionPanelStoryArgs>

export const RecentDirectories: Story = {
  name: 'The palette lists recent directories under an empty input',
  args: paletteArgs,
}

export const DirectoryQueryHighlightsFirstMatch: Story = {
  name: 'Typing a query highlights the first matching directory',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      directoryQuery: 'service',
      directories: exampleSessionDirectories.filter((directory) =>
        directory.path.includes('service'),
      ),
    }),
  },
}

export const ClaudeCodeCanStart: Story = {
  name: 'A chosen directory becomes a chip and Claude Code is highlighted to start',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
    }),
  },
}

export const CodexOptions: Story = {
  name: 'Codex is highlighted and only its options are listed',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      engine: 'codex',
    }),
  },
}

export const ModelValues: Story = {
  name: 'The Model row is highlighted with its values and left and right hints',
  args: {
    ...paletteArgs,
    defaultRow: 'model',
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
    }),
  },
}

export const EffortValuesMatchSelectedModel: Story = {
  name: 'Effort lists only the levels accepted by the chosen model',
  args: {
    ...paletteArgs,
    defaultRow: 'effort',
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      engineOptions: {
        ...createNewSessionStoryState().engineOptions,
        claude: {
          ...createNewSessionStoryState().engineOptions.claude,
          selectedModel: 'fixture-model-comet',
          activeModelOption: exampleModelOptions.models[1],
        },
      },
    }),
  },
}

export const WorktreeIsOn: Story = {
  name: 'New worktree from main is on',
  args: {
    ...paletteArgs,
    defaultRow: 'worktree',
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      worktree: true,
    }),
  },
}

export const RestoredDraftWhileWriting: Story = {
  name: 'The restored draft notice appears under the input while writing',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      initialMessage: 'Continue the unfinished task.',
      restoredAt: '2026-05-06T12:03:00Z',
    }),
  },
}

export const SkillSuggestionsWhileWriting: Story = {
  name: 'Typing / under a chosen directory lists matching skills below the input',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      initialMessage: '/de',
      skillSuggestions: [
        { name: 'deploy', description: 'Prepare a deployment.' },
        { name: 'describe', description: 'Summarize a project.' },
      ],
    }),
  },
}

export const RestoredDraftWhileChoosing: Story = {
  name: 'The restored draft notice appears under the input while choosing a directory',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      directoryQuery: 'service',
      restoredAt: '2026-05-06T12:03:00Z',
    }),
  },
}

export const SessionIsStarting: Story = {
  name: 'Start is dimmed while the session starts',
  args: {
    ...paletteArgs,
    launchPending: true,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
    }),
  },
}

export const ModelOptionsAreLoading: Story = {
  name: 'Model and Effort show loading while model options are fetched',
  args: {
    ...paletteArgs,
    defaultRow: 'model',
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      engineOptions: {
        claude: {
          modelOptions: null,
          isLoading: true,
          error: null,
          selectedModel: null,
          selectedEffort: null,
          activeModelOption: undefined,
        },
        codex: {
          modelOptions: null,
          isLoading: true,
          error: null,
          selectedModel: null,
          selectedEffort: null,
          activeModelOption: undefined,
        },
      },
    }),
  },
}

export const LaunchError: Story = {
  name: 'A launch error appears under the input',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      error: 'The session could not be started.',
    }),
  },
}

export const IPhoneDirectoryList: Story = {
  name: 'The iPhone hides directory paths and keyboard hints',
  args: { ...paletteArgs, isMobile: true },
  decorators: [iPhoneLayoutDecorator],
}

export const IPhoneOptions: Story = {
  name: 'The iPhone lists both engines and their options',
  args: {
    ...paletteArgs,
    isMobile: true,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
    }),
  },
  decorators: [iPhoneLayoutDecorator],
}

export const PaneDirectoryChooser: Story = {
  name: 'The directory step outside the palette labels Enter as Choose',
  args: paneArgs,
}
