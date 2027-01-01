import type { SessionDirectory, SessionModelOptions } from '#new-session-api'
import { DEFAULT_NEW_SESSION_START_FROM } from '#new-session-start-from-model'
import type { NewSessionState } from '#use-new-session'

export const exampleModelOptions: SessionModelOptions = {
  defaultModel: 'fixture-model-orbit',
  defaultEffort: 'medium',
  models: [
    {
      id: 'fixture-model-orbit',
      label: 'Orbit',
      defaultEffort: 'medium',
      efforts: ['low', 'medium', 'high'],
    },
    {
      id: 'fixture-model-comet',
      label: 'Comet',
      defaultEffort: 'high',
      efforts: ['low', 'high'],
    },
  ],
}

export const exampleSessionDirectories: SessionDirectory[] = [
  {
    path: '/Users/example/work/service',
    displayPath: '~/work/service',
    source: 'recent',
    lastUsedAt: '2026-05-06T10:00:00Z',
  },
  {
    path: '/Users/example/work/handbook',
    displayPath: '~/work/handbook',
    source: 'repo',
  },
  {
    path: '/Users/example/work/scratch',
    displayPath: '~/work/scratch',
    source: 'path',
  },
]

export function createNewSessionStoryState(
  overrides: Partial<NewSessionState> = {},
): NewSessionState {
  return {
    directoryQuery: '',
    directories: exampleSessionDirectories,
    selectedDirectory: null,
    engine: 'claude',
    engineOptions: {
      claude: {
        modelOptions: exampleModelOptions,
        isLoading: false,
        error: null,
        selectedModel: null,
        selectedEffort: null,
        activeModelOption: exampleModelOptions.models[0],
      },
      codex: {
        modelOptions: exampleModelOptions,
        isLoading: false,
        error: null,
        selectedModel: null,
        selectedEffort: null,
        activeModelOption: exampleModelOptions.models[0],
      },
    },
    startFrom: DEFAULT_NEW_SESSION_START_FROM,
    vibe: {
      on: false,
      access: 'allowed',
      note: null,
      press: () => undefined,
      dismissNote: () => undefined,
      retry: () => undefined,
    },
    initialMessage: '',
    attachments: [],
    attachmentError: null,
    isProcessingAttachments: false,
    isPreparingLaunch: false,
    restoredAt: null,
    skillSuggestions: [],
    isLoadingDirectories: false,
    directoryError: null,
    launchError: null,
    setLaunchError: () => undefined,
    setDirectoryQuery: () => undefined,
    chooseDirectory: () => undefined,
    setEngine: () => undefined,
    chooseModelFor: () => undefined,
    chooseEffortFor: () => undefined,
    retryModelOptions: () => undefined,
    setStartFrom: () => undefined,
    setInitialMessage: () => undefined,
    addAttachments: () => undefined,
    removeAttachment: () => undefined,
    start: () => Promise.resolve(),
    clearDraft: () => undefined,
    reset: () => undefined,
    ...overrides,
  }
}
