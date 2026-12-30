import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import type { AttachmentPreview } from '#components/attachment-preview-list'
import { NewSessionPanel } from '#components/new-session-panel'
import {
  createNewSessionStoryState,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'
import type { NewSessionState } from '#use-new-session'

const selectedDirectory = exampleSessionDirectories[0] ?? null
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

const writingState = (
  overrides: Partial<NewSessionState> = {},
): NewSessionState =>
  createNewSessionStoryState({ selectedDirectory, ...overrides })

const modelOptionsState = (
  claude: Partial<NewSessionState['engineOptions']['claude']>,
): NewSessionState => {
  const { engineOptions } = createNewSessionStoryState()
  return writingState({
    engineOptions: {
      ...engineOptions,
      claude: { ...engineOptions.claude, ...claude },
    },
  })
}

const loadingModels = {
  modelOptions: null,
  isLoading: true,
  activeModelOption: undefined,
}
const failedModels = {
  modelOptions: null,
  error: 'The models could not be loaded.',
  activeModelOption: undefined,
}
const longMessage = Array.from(
  { length: 40 },
  (_, index) => `${String(index + 1)}. Check one more step of the example.`,
).join('\n')
const skillState = writingState({
  initialMessage: '/de',
  skillSuggestions: [
    { name: 'deploy', description: 'Prepare a deployment.' },
    { name: 'describe', description: 'Summarize a project.' },
  ],
})
const restoredState = writingState({
  initialMessage: 'Continue the unfinished task.',
  restoredAt: '2026-05-06T12:03:00Z',
})
const preparingState = writingState({
  initialMessage: 'Look at the sketch.',
  attachments: [firstExampleAttachment],
  isPreparingLaunch: true,
})
const failedState = writingState({
  initialMessage: 'Continue the unfinished task.',
  launchError: 'The session could not be started.',
})

type NewSessionPanelStoryArgs = Parameters<typeof NewSessionPanel>[0]
const paletteArgs = {
  place: 'palette',
  state: writingState(),
  now: new Date('2026-05-06T12:00:00Z'),
  onOpenForm: () => undefined,
  onClose: () => undefined,
  onStart: () => undefined,
} satisfies NewSessionPanelStoryArgs
const paneArgs = {
  place: 'pane',
  state: writingState(),
  autoFocus: true,
  now: new Date('2026-05-06T12:00:00Z'),
  onClose: () => undefined,
  onStart: () => undefined,
} satisfies NewSessionPanelStoryArgs
const phoneArgs = {
  ...paneArgs,
  autoFocus: false,
  isMobile: true,
} satisfies NewSessionPanelStoryArgs
const iPhoneLayoutDecorator: Decorator = (Story) => (
  <div
    className="story-mobile-layout"
    style={{ display: 'flex', width: 390, height: 844 }}
  >
    <Story />
  </div>
)
const phone = { decorators: [iPhoneLayoutDecorator] }

const meta = {
  component: NewSessionPanel,
  args: paletteArgs,
  decorators: [
    (Story) => (
      <div
        style={{
          display: 'flex',
          width: 'min(760px, 100%)',
          height: 'min(700px, 80vh)',
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<NewSessionPanelStoryArgs>

export default meta
type Story = StoryObj<NewSessionPanelStoryArgs>

export const RecentDirectories: Story = {
  name: 'The palette lists recent directories under an empty input',
  args: { ...paletteArgs, state: createNewSessionStoryState() },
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

export const PaneDirectoryChooser: Story = {
  name: 'The directory step outside the palette labels Enter as Choose',
  args: { ...paneArgs, state: createNewSessionStoryState() },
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

export const Writing: Story = {
  name: 'The form has its settings in the message box with Claude Code',
  args: paneArgs,
}

export const Codex: Story = {
  name: 'Engine is focused and shows Codex',
  args: {
    ...paneArgs,
    defaultFocusedSetting: 'engine',
    state: writingState({ engine: 'codex' }),
  },
}

export const ModelListIsOpen: Story = {
  name: 'The Model list is open with a check on the selected model',
  args: { ...paneArgs, defaultOpenSetting: 'model' },
}

export const ModelOptionsAreLoading: Story = {
  name: 'Model and Effort show loading while model options are fetched',
  args: { ...paneArgs, state: modelOptionsState(loadingModels) },
}

export const ModelOptionsFailed: Story = {
  name: 'The reason and Retry are open after the model list failed to load',
  args: {
    ...paneArgs,
    defaultOpenSetting: 'model',
    state: modelOptionsState(failedModels),
  },
}

export const LongMessage: Story = {
  name: 'A long first message grows the field and the form scrolls',
  args: {
    ...paneArgs,
    state: writingState({ initialMessage: longMessage }),
  },
}

export const WorktreeIsOn: Story = {
  name: 'The form starts from a new worktree from main',
  args: {
    ...paneArgs,
    state: writingState({ startFrom: { kind: 'new-worktree' } }),
  },
}

export const ThreeImages: Story = {
  name: 'Three pasted images appear above the first message',
  args: {
    ...paneArgs,
    state: writingState({ attachments: exampleAttachments }),
  },
}

export const AttachmentsExceedLimit: Story = {
  name: 'The status warns that the attachments exceed the limit',
  args: {
    ...paneArgs,
    state: writingState({
      attachments: exampleAttachments,
      attachmentError:
        'seventeenth-image.png exceeds the limit of 16 attachments per message',
    }),
  },
}

export const SkillSuggestions: Story = {
  name: 'Typing / lists matching skills above the message box',
  args: { ...paneArgs, state: skillState },
}

export const RestoredDraft: Story = {
  name: 'The restored draft notice appears under the message box',
  args: { ...paneArgs, state: restoredState },
}

export const ChangingDirectory: Story = {
  name: 'The candidates cover the form while its directory is being changed',
  args: { ...paneArgs, defaultChangingDirectory: true },
}

export const Preparing: Story = {
  name: 'The form is dimmed while attachments are prepared',
  args: { ...paneArgs, state: preparingState },
}

export const LaunchFailed: Story = {
  name: 'A launch error appears in red under the message box',
  args: { ...paneArgs, state: failedState },
}

export const PaletteWriting: Story = {
  name: 'The palette shows the form under its New session heading',
}

export const PaletteStarting: Story = {
  name: 'The palette is dimmed while it waits for the session',
  args: { ...paletteArgs, launchPending: true },
}

export const PaletteLaunchFailed: Story = {
  name: 'The palette shows a launch error under the message box',
  args: { ...paletteArgs, state: failedState },
}

export const IPhoneDirectoryList: Story = {
  name: 'The iPhone hides directory paths and keyboard hints',
  args: {
    ...paletteArgs,
    isMobile: true,
    state: createNewSessionStoryState(),
  },
  ...phone,
}

export const IPhonePaneSearchWithImage: Story = {
  name: 'The iPhone + screen searches with an image waiting for the first message',
  args: {
    ...phoneArgs,
    state: createNewSessionStoryState({
      attachments: [firstExampleAttachment],
    }),
  },
  ...phone,
}

export const IPhoneWriting: Story = {
  name: 'On iPhone the settings are native selects without keyboard hints',
  args: phoneArgs,
  ...phone,
}

export const IPhoneCodex: Story = {
  name: 'On iPhone Engine shows Codex',
  args: { ...phoneArgs, state: writingState({ engine: 'codex' }) },
  ...phone,
}

export const IPhoneModelFocused: Story = {
  name: 'On iPhone Model is focused',
  args: { ...phoneArgs, defaultFocusedSetting: 'model' },
  ...phone,
}

export const IPhoneModelOptionsAreLoading: Story = {
  name: 'On iPhone Model and Effort show loading',
  args: { ...phoneArgs, state: modelOptionsState(loadingModels) },
  ...phone,
}

export const IPhoneModelOptionsFailed: Story = {
  name: 'On iPhone the reason and Retry are open after the model list failed to load',
  args: {
    ...phoneArgs,
    defaultOpenSetting: 'model',
    state: modelOptionsState(failedModels),
  },
  ...phone,
}

export const IPhoneLongMessage: Story = {
  name: 'On iPhone a long first message grows the field and the form scrolls',
  args: {
    ...phoneArgs,
    state: writingState({ initialMessage: longMessage }),
  },
  ...phone,
}

export const IPhoneThreeImages: Story = {
  name: 'On iPhone three images have 44px controls',
  args: {
    ...phoneArgs,
    state: writingState({ attachments: exampleAttachments }),
  },
  ...phone,
}

export const IPhoneSkillSuggestions: Story = {
  name: 'On iPhone the matching skills are listed above the message box',
  args: { ...phoneArgs, state: skillState },
  ...phone,
}

export const IPhoneRestoredDraft: Story = {
  name: 'On iPhone the restored draft notice appears under the message box',
  args: { ...phoneArgs, state: restoredState },
  ...phone,
}

export const IPhoneChangingDirectory: Story = {
  name: 'On iPhone the candidates cover the form while its directory is being changed',
  args: { ...phoneArgs, defaultChangingDirectory: true },
  ...phone,
}

export const IPhonePreparing: Story = {
  name: 'On iPhone the form is dimmed while attachments are prepared',
  args: { ...phoneArgs, state: preparingState },
  ...phone,
}

export const IPhoneLaunchFailed: Story = {
  name: 'On iPhone a launch error appears in red under the message box',
  args: { ...phoneArgs, state: failedState },
  ...phone,
}
