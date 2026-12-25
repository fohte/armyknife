import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import type { AttachmentPreview } from '#components/attachment-preview-list'
import { NewSessionPanel } from '#components/new-session-panel'
import {
  createNewSessionStoryState,
  exampleModelOptions,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'

const selectedDirectory = exampleSessionDirectories[0]
type StoryAttachment = AttachmentPreview & { file: File }
const firstExampleAttachment: StoryAttachment = {
  id: 'sketch-one',
  name: 'sketch-one.png',
  size: 2048,
  file: new File([new Uint8Array(2048)], 'sketch-one.png', {
    type: 'image/png',
  }),
  previewUrl:
    'data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96"%3E%3Crect width="96" height="96" fill="%23426374"/%3E%3Ccircle cx="48" cy="48" r="24" fill="%23f4c95d"/%3E%3C/svg%3E',
}
const exampleAttachments: StoryAttachment[] = [
  firstExampleAttachment,
  {
    id: 'sketch-two',
    name: 'sketch-two.png',
    size: 4096,
    file: new File([new Uint8Array(4096)], 'sketch-two.png', {
      type: 'image/png',
    }),
    previewUrl:
      'data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96"%3E%3Crect width="96" height="96" fill="%23634274"/%3E%3Cpath d="M18 70 46 25l32 45Z" fill="%23f4c95d"/%3E%3C/svg%3E',
  },
  {
    id: 'sketch-three',
    name: 'sketch-three.png',
    size: 3072,
    file: new File([new Uint8Array(3072)], 'sketch-three.png', {
      type: 'image/png',
    }),
    previewUrl:
      'data:image/svg+xml,%3Csvg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96"%3E%3Crect width="96" height="96" fill="%233f7042"/%3E%3Cpath d="M48 17 58 39l24 3-18 16 5 24-21-12-21 12 5-24-18-16 24-3Z" fill="%23f4c95d"/%3E%3C/svg%3E',
  },
]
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
      <div style={{ width: 'min(680px, 100%)', height: 'min(700px, 80vh)' }}>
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
  name: 'A chosen directory fills the Directory field and Claude Code is highlighted to start',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
    }),
  },
}

export const CodexOptions: Story = {
  name: "Codex is highlighted while both engines' options are listed",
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

const changingDirectoryState = createNewSessionStoryState({
  selectedDirectory: selectedDirectory ?? null,
  initialMessage: 'Continue the unfinished task.',
})

export const ChangingDirectory: Story = {
  name: 'The candidates cover the form while its directory is being changed',
  args: {
    ...paletteArgs,
    defaultChangingDirectory: true,
    state: changingDirectoryState,
  },
}

export const IPhoneChangingDirectory: Story = {
  name: 'On iPhone the candidates cover the form while its directory is being changed',
  args: {
    ...paneArgs,
    isMobile: true,
    defaultChangingDirectory: true,
    state: changingDirectoryState,
  },
  decorators: [iPhoneLayoutDecorator],
}

export const IPhonePaneSearchWithImage: Story = {
  name: 'The iPhone + screen searches with an image waiting for the first message',
  args: {
    ...paneArgs,
    isMobile: true,
    state: createNewSessionStoryState({
      attachments: [firstExampleAttachment],
    }),
  },
  decorators: [iPhoneLayoutDecorator],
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
      launchError: 'The session could not be started.',
    }),
  },
}

export const IPhoneDirectoryList: Story = {
  name: 'The iPhone hides directory paths and keyboard hints',
  args: { ...paletteArgs, isMobile: true },
  decorators: [iPhoneLayoutDecorator],
}

export const IPhoneOptions: Story = {
  name: 'The iPhone lists both engines without keyboard hints',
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

export const PaneWithThreePastedImages: Story = {
  name: 'The pane shows three pasted images above the first message',
  args: {
    ...paneArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      attachments: exampleAttachments,
    }),
  },
}

export const IPhonePaneWithThreeImages: Story = {
  name: 'On iPhone the pane shows three images with 44px controls',
  args: {
    ...paneArgs,
    isMobile: true,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      attachments: exampleAttachments,
    }),
  },
  decorators: [iPhoneLayoutDecorator],
}

export const ImageBeforeChoosingDirectory: Story = {
  name: 'An image pasted while searching is listed as added to the first message',
  args: {
    ...paneArgs,
    state: createNewSessionStoryState({
      attachments: [firstExampleAttachment],
    }),
  },
}

export const PaletteWithPastedImage: Story = {
  name: 'The palette shows a pasted image in the same box',
  args: {
    ...paletteArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      attachments: [firstExampleAttachment],
    }),
  },
}

export const AttachmentsExceedLimit: Story = {
  name: 'The status warns that the attachments exceed the limit',
  args: {
    ...paneArgs,
    state: createNewSessionStoryState({
      selectedDirectory: selectedDirectory ?? null,
      attachments: exampleAttachments,
      attachmentError:
        'seventeenth-image.png exceeds the limit of 16 attachments per message',
    }),
  },
}
