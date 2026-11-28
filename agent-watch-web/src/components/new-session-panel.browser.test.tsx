import '#index.css'

import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { NewSessionPanel } from '#components/new-session-panel'
import type {
  LaunchSessionRequest,
  SessionDirectory,
  SessionEngine,
} from '#new-session-api'
import {
  createNewSessionStoryState,
  exampleModelOptions,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'
import type { NewSessionState } from '#use-new-session'

type PanelCase = {
  name: string
  place?: 'palette' | 'pane'
  initial?: Partial<NewSessionState>
  defaultRow?: 'engine' | 'worktree' | 'model' | 'effort'
  launchPending?: boolean
  isMobile?: boolean
  action: () => Promise<void>
  expected: {
    startCalls: unknown[]
    openFormCalls: unknown[]
    closeCalls: unknown[]
    inputLabel: string | null
    inputValue: string | null
    selectedOption: string | null
    checkedValues: string[]
  }
}

let container: HTMLDivElement
let root: Root | null = null

function createStartMock() {
  return vi.fn<(request: LaunchSessionRequest) => void>()
}

function createCallbackMock() {
  return vi.fn<() => void>()
}

let start: ReturnType<typeof createStartMock>
let openForm: ReturnType<typeof createCallbackMock>
let close: ReturnType<typeof createCallbackMock>

function PanelHarness({
  place = 'palette',
  initial = {},
  defaultRow = 'engine',
  launchPending = false,
  isMobile = false,
}: Omit<PanelCase, 'name' | 'action' | 'expected'>) {
  const base = createNewSessionStoryState(initial)
  const [directoryQuery, setDirectoryQuery] = useState(base.directoryQuery)
  const directories =
    directoryQuery.trim().length === 0
      ? base.directories
      : base.directories.filter((directory) =>
          directory.path
            .toLowerCase()
            .includes(directoryQuery.trim().toLowerCase()),
        )
  const [selectedDirectory, setSelectedDirectory] = useState(
    base.selectedDirectory,
  )
  const [engine, setEngine] = useState(base.engine)
  const [worktree, setWorktree] = useState(base.worktree)
  const [initialMessage, setInitialMessage] = useState(base.initialMessage)
  const [error, setError] = useState(base.error)
  const [restoredAt, setRestoredAt] = useState(base.restoredAt)
  const [engineOptions, setEngineOptions] = useState(base.engineOptions)

  const chooseModelFor = (target: SessionEngine, model: string | null) => {
    setEngineOptions((current) => {
      const currentOptions = current[target]
      const activeModelOption =
        model === null
          ? (currentOptions.modelOptions?.models.find(
              ({ id }) => id === currentOptions.modelOptions?.defaultModel,
            ) ?? currentOptions.activeModelOption)
          : currentOptions.modelOptions?.models.find(({ id }) => id === model)
      const selectedEffort =
        currentOptions.selectedEffort !== null &&
        activeModelOption !== undefined &&
        !activeModelOption.efforts.includes(currentOptions.selectedEffort)
          ? null
          : currentOptions.selectedEffort
      return {
        ...current,
        [target]: {
          ...currentOptions,
          selectedModel: model,
          selectedEffort,
          activeModelOption,
        },
      }
    })
  }
  const chooseEffortFor = (target: SessionEngine, effort: string | null) => {
    setEngineOptions((current) => ({
      ...current,
      [target]: { ...current[target], selectedEffort: effort },
    }))
  }
  const currentOptions = engineOptions[engine]
  const state: NewSessionState = {
    ...base,
    directoryQuery,
    directories,
    selectedDirectory,
    engine,
    worktree,
    initialMessage,
    error,
    restoredAt,
    engineOptions,
    modelOptions: currentOptions.modelOptions,
    isLoadingModelOptions: currentOptions.isLoading,
    modelOptionsError: currentOptions.error,
    selectedModel: currentOptions.selectedModel,
    selectedEffort: currentOptions.selectedEffort,
    activeModelOption: currentOptions.activeModelOption,
    setLaunchError: setError,
    setDirectoryQuery,
    chooseDirectory: (directory: SessionDirectory | null) => {
      setSelectedDirectory(directory)
      if (directory !== null) setDirectoryQuery('')
      setError(null)
    },
    setEngine,
    chooseModel: (model) => {
      chooseModelFor(engine, model)
    },
    setSelectedEffort: (effort) => {
      chooseEffortFor(engine, effort)
    },
    chooseModelFor,
    chooseEffortFor,
    setWorktree,
    setInitialMessage,
    start: (onStart, engineOverride) => {
      if (selectedDirectory === null) return
      const targetEngine = engineOverride ?? engine
      const options = engineOptions[targetEngine]
      const chosenModel = options.selectedModel
      const activeModel = options.activeModelOption
      const reasoningEffort =
        options.selectedEffort ??
        (chosenModel === null ? null : (activeModel?.defaultEffort ?? null))
      onStart({
        directory: selectedDirectory.path,
        engine: targetEngine,
        worktree,
        ...(chosenModel === null ? {} : { model: chosenModel }),
        ...(reasoningEffort === null ? {} : { reasoningEffort }),
        initialMessage,
      })
    },
    clearDraft: () => {
      setDirectoryQuery('')
      setSelectedDirectory(null)
      setEngine('claude')
      setWorktree(false)
      setInitialMessage('')
      setError(null)
      setRestoredAt(null)
    },
    reset: () => undefined,
  }

  return (
    <NewSessionPanel
      {...(place === 'palette' ? { place, onOpenForm: openForm } : { place })}
      defaultRow={defaultRow}
      isMobile={isMobile}
      launchPending={launchPending}
      onClose={close}
      onStart={start}
      state={state}
      now={new Date('2026-05-06T12:00:00Z')}
    />
  )
}

function requireInput() {
  const input = container.querySelector<HTMLTextAreaElement>('textarea')
  if (input === null) throw new Error('The panel input is missing')
  return input
}

function snapshot() {
  const selected = container.querySelector<HTMLElement>(
    '[role="option"][aria-selected="true"]',
  )
  const selectedOption =
    selected === null
      ? null
      : (selected.getAttribute('aria-label') ??
        selected.id.split('-').slice(-2).join('-'))
  return {
    startCalls: start.mock.calls,
    openFormCalls: openForm.mock.calls,
    closeCalls: close.mock.calls,
    inputLabel:
      container.querySelector('textarea')?.getAttribute('aria-label') ?? null,
    inputValue:
      container.querySelector<HTMLTextAreaElement>('textarea')?.value ?? null,
    selectedOption,
    checkedValues: Array.from(
      container.querySelectorAll<HTMLElement>(
        '[role="radio"][aria-checked="true"]',
      ),
    ).map((radio) => radio.textContent.trim()),
  }
}

async function key(keys: string) {
  requireInput().focus()
  await userEvent.keyboard(keys)
}

function dispatchImeEnter(isComposing: boolean, keyCode?: number) {
  const event = new KeyboardEvent('keydown', {
    bubbles: true,
    isComposing,
    key: 'Enter',
  })
  if (keyCode !== undefined)
    Object.defineProperty(event, 'keyCode', { value: keyCode })
  act(() => {
    requireInput().dispatchEvent(event)
  })
}

function requireElement(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null)
    throw new Error(`Expected element not found: ${selector}`)
  return element
}

function requireRadio(label: string) {
  const radio = Array.from(
    container.querySelectorAll<HTMLElement>('[role="radio"]'),
  ).find((element) => element.textContent === label)
  if (radio === undefined) throw new Error(`Expected radio not found: ${label}`)
  return radio
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  start = createStartMock()
  openForm = createCallbackMock()
  close = createCallbackMock()
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

const selectedDirectory = exampleSessionDirectories[0] ?? null
const startRequest = (
  engine: SessionEngine = 'claude',
): LaunchSessionRequest => ({
  directory: selectedDirectory?.path ?? '',
  engine,
  worktree: false,
  initialMessage: '',
})

const keyCases: PanelCase[] = [
  {
    name: 'ArrowDown selects the next directory',
    action: () => key('{ArrowDown}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/handbook',
      checkedValues: [],
    },
  },
  {
    name: 'Typing a directory query resets the highlight to its first match',
    action: async () => {
      await key('{ArrowDown}')
      await userEvent.type(requireInput(), 'service')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: 'service',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'ArrowUp stays on the first directory',
    action: () => key('{ArrowUp}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Enter in the palette opens the form with the chosen directory',
    action: () => key('{Enter}'),
    expected: {
      startCalls: [],
      openFormCalls: [[]],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Enter in the pane chooses a directory in place',
    place: 'pane',
    action: () => key('{Enter}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Tab in the palette chooses a directory and keeps writing',
    action: () => key('{Tab}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Shift+Enter is ignored while choosing a directory',
    action: () => key('{Shift>}{Enter}{/Shift}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Escape closes the panel',
    action: () => key('{Escape}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [[]],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Composition Enter does not choose a directory',
    action: () => {
      dispatchImeEnter(true)
      return Promise.resolve()
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Legacy IME keyCode 229 does not choose a directory',
    action: () => {
      dispatchImeEnter(false, 229)
      return Promise.resolve()
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Enter starts Claude Code',
    initial: { selectedDirectory },
    action: () => key('{Enter}'),
    expected: {
      startCalls: [[startRequest()]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowDown then Enter starts Codex',
    initial: { selectedDirectory },
    action: () => key('{ArrowDown}{Enter}'),
    expected: {
      startCalls: [[startRequest('codex')]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'codex-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowDown reaches the worktree row',
    initial: { selectedDirectory },
    action: () => key('{ArrowDown}{ArrowDown}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'codex-worktree',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowRight turns worktree on',
    initial: { selectedDirectory },
    defaultRow: 'worktree',
    action: () => key('{ArrowRight}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-worktree',
      checkedValues: ['on', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowRight picks the next model',
    initial: { selectedDirectory },
    defaultRow: 'model',
    action: () => key('{ArrowRight}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-model',
      checkedValues: ['off', 'Comet', 'high'],
    },
  },
  {
    name: 'ArrowLeft moves the caret before changing the selected model',
    initial: {
      selectedDirectory,
      initialMessage: 'task',
      engineOptions: {
        ...createNewSessionStoryState().engineOptions,
        claude: {
          ...createNewSessionStoryState().engineOptions.claude,
          selectedModel: 'fixture-model-comet',
          activeModelOption: exampleModelOptions.models[1],
        },
      },
    },
    defaultRow: 'model',
    action: () => {
      const input = requireInput()
      input.focus()
      input.setSelectionRange(2, 2)
      return key('{ArrowLeft}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task',
      selectedOption: 'claude-model',
      checkedValues: ['off', 'Comet', 'high'],
    },
  },
  {
    name: 'ArrowUp stays in a multiline message when the caret can move',
    initial: { selectedDirectory, initialMessage: 'first\nsecond' },
    action: () => {
      const input = requireInput()
      input.focus()
      input.setSelectionRange('first\nsecond'.length, 'first\nsecond'.length)
      return key('{ArrowUp}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'first\nsecond',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowLeft lowers effort',
    initial: {
      selectedDirectory,
      engineOptions: {
        ...createNewSessionStoryState().engineOptions,
        claude: {
          ...createNewSessionStoryState().engineOptions.claude,
          selectedEffort: 'high',
        },
      },
    },
    defaultRow: 'effort',
    action: () => key('{ArrowLeft}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-effort',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Enter on an option row starts the selected engine',
    initial: { selectedDirectory },
    defaultRow: 'model',
    action: () => key('{Enter}'),
    expected: {
      startCalls: [[startRequest()]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-model',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Shift+Enter and Alt+Enter insert new lines',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.type(requireInput(), 'task')
      await key('{Shift>}{Enter}{/Shift}{Alt>}{Enter}{/Alt}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task\n\n',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Meta+Enter starts the session',
    initial: { selectedDirectory },
    action: () => key('{Meta>}{Enter}{/Meta}'),
    expected: {
      startCalls: [[startRequest()]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Backspace on an empty message returns to directories',
    initial: { selectedDirectory },
    action: () => key('{Backspace}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Backspace with text keeps the writing step',
    initial: { selectedDirectory, initialMessage: 'task' },
    action: () => key('{Backspace}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'tas',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Enter is ignored while a launch is pending',
    initial: { selectedDirectory },
    launchPending: true,
    action: () => key('{Enter}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'IME Enter does not start a session',
    initial: { selectedDirectory },
    action: () => {
      dispatchImeEnter(true)
      return Promise.resolve()
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Escape closes the writing panel',
    initial: { selectedDirectory },
    action: () => key('{Escape}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [[]],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
]

it.each(keyCases)('$name', async (testCase) => {
  root = createRoot(container)
  act(() => {
    root?.render(<PanelHarness {...testCase} />)
  })
  await act(async () => testCase.action())
  expect(snapshot()).toEqual(testCase.expected)
})

const clickCases: PanelCase[] = [
  {
    name: 'Clicking an engine row starts it',
    initial: { selectedDirectory },
    action: () =>
      userEvent.click(requireElement('[role="option"][id$="claude-engine"]')),
    expected: {
      startCalls: [[startRequest()]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Clicking a model value selects it',
    initial: { selectedDirectory },
    action: () => userEvent.click(requireRadio('Comet')),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-model',
      checkedValues: ['off', 'Comet', 'high'],
    },
  },
  {
    name: 'Clicking Default stores the default model as null',
    initial: {
      selectedDirectory,
      engineOptions: {
        ...createNewSessionStoryState().engineOptions,
        claude: {
          ...createNewSessionStoryState().engineOptions.claude,
          modelOptions: {
            ...exampleModelOptions,
            defaultModel: null,
            defaultEffort: null,
          },
          selectedModel: 'fixture-model-comet',
          selectedEffort: 'high',
        },
      },
    },
    action: () =>
      userEvent.click(requireElement('[id$="claude-model"] [role="radio"]')),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-model',
      checkedValues: ['off', 'Default', 'high'],
    },
  },
  {
    name: 'Clicking Default stores the default effort as null',
    initial: {
      selectedDirectory,
      engineOptions: {
        ...createNewSessionStoryState().engineOptions,
        claude: {
          ...createNewSessionStoryState().engineOptions.claude,
          activeModelOption: {
            ...exampleModelOptions.models[0],
            defaultEffort: null,
          },
          selectedEffort: 'high',
        },
      },
    },
    action: () =>
      userEvent.click(requireElement('[id$="claude-effort"] [role="radio"]')),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-effort',
      checkedValues: ['off', 'Orbit', 'Default'],
    },
  },
  {
    name: 'Clicking a directory in the palette opens the form',
    action: () =>
      userEvent.click(
        requireElement(
          '[aria-label="Select directory /Users/example/work/service"]',
        ),
      ),
    expected: {
      startCalls: [],
      openFormCalls: [[]],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Clicking the directory chip returns to choosing',
    initial: { selectedDirectory },
    action: () =>
      userEvent.click(requireElement('[aria-label^="Change directory"]')),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Clear removes the restored draft',
    initial: {
      restoredAt: '2026-05-06T12:03:00Z',
      selectedDirectory,
      initialMessage: 'draft text',
    },
    action: () =>
      userEvent.click(requireElement('.new-session-restored-notice button')),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
]

it.each(clickCases)('$name', async (testCase) => {
  root = createRoot(container)
  act(() => {
    root?.render(<PanelHarness {...testCase} />)
  })
  await act(async () => testCase.action())
  expect(snapshot()).toEqual(testCase.expected)
})
