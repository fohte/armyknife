import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { NewSessionPanel } from '#components/new-session-panel'
import type {
  LaunchSessionRequest,
  SessionDirectory,
  SessionEngine,
  SessionModelOptions,
} from '#new-session-api'
import {
  emptyNewSessionDraftFields,
  encodeNewSessionDraft,
  NEW_SESSION_DRAFT_STORAGE_KEY,
  type NewSessionDraftFields,
} from '#new-session-draft'
import type { NewSessionModelSelection } from '#new-session-selection'
import {
  exampleModelOptions,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'
import { type NewSessionState, useNewSession } from '#use-new-session'

type PanelInitial = {
  directoryQuery?: string
  selectedDirectory?: SessionDirectory | null
  engine?: SessionEngine
  selections?: Record<SessionEngine, NewSessionModelSelection>
  worktree?: boolean
  initialMessage?: string
  restoredAt?: string
}

type PanelCase = {
  name: string
  place?: 'palette' | 'pane'
  initial?: PanelInitial
  modelOptions?: SessionModelOptions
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
    skillOptions?: string[]
    activeSkill?: string
    attachments?: string[]
    thumbnails?: string[]
    fileChooserOpened?: boolean
    footer?: { images: string[]; role: string | null; text: string | null }
    focused?: string | null
    status?: { role: string | null; text: string | null }
  }
  snapshotFields?: (
    | 'attachments'
    | 'thumbnails'
    | 'fileChooserOpened'
    | 'footer'
    | 'focused'
    | 'status'
  )[]
}

let container: HTMLDivElement
let root: Root | null = null
let currentState: NewSessionState | null = null
let directoryRequestCount = 0
let lastDirectoryQuery: string | null = null
let fileChooserOpened = false
const skillSuggestionsByEngine = {
  claude: [
    { name: 'deploy', description: 'Prepare a deployment.' },
    { name: 'describe', description: 'Summarize a project.' },
  ],
  codex: [{ name: 'develop', description: 'Implement a change.' }],
}

function createStartMock() {
  return vi.fn<(request: LaunchSessionRequest) => void>()
}

function createCallbackMock() {
  return vi.fn<() => void>()
}

let start: ReturnType<typeof createStartMock>
let openForm: ReturnType<typeof createCallbackMock>
let close: ReturnType<typeof createCallbackMock>
let modelOptionsResponse = exampleModelOptions

function PanelHarness({
  place = 'palette',
  defaultRow = 'engine',
  launchPending = false,
  isMobile = false,
}: Pick<PanelCase, 'place' | 'defaultRow' | 'launchPending' | 'isMobile'>) {
  const state = useNewSession(true)
  currentState = state

  return (
    <NewSessionPanel
      {...(place === 'palette' ? { place, onOpenForm: openForm } : { place })}
      defaultRow={defaultRow}
      isMobile={isMobile}
      {...(place === 'pane' ? { autoFocus: !isMobile } : {})}
      launchPending={launchPending}
      onClose={close}
      onStart={start}
      state={state}
      now={new Date('2026-05-06T12:00:00Z')}
    />
  )
}

function requestUrl(input: RequestInfo | URL) {
  if (typeof input === 'string') return input
  if (input instanceof URL) return input.href
  return input.url
}

function storeInitialDraft(initial: PanelInitial | undefined) {
  const defaults = emptyNewSessionDraftFields()
  const fields: NewSessionDraftFields = {
    ...defaults,
    directory: initial?.selectedDirectory ?? null,
    directoryQuery: initial?.directoryQuery ?? '',
    engine: initial?.engine ?? 'claude',
    selections: initial?.selections ?? {
      claude: { model: null, effort: null },
      codex: { model: null, effort: null },
    },
    worktree: initial?.worktree ?? false,
    initialMessage: initial?.initialMessage ?? '',
  }
  const draft = encodeNewSessionDraft(
    fields,
    initial?.restoredAt ?? '2026-05-06T12:03:00.000Z',
  )
  if (draft === '')
    window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  else window.localStorage.setItem(NEW_SESSION_DRAFT_STORAGE_KEY, draft)
}

async function renderPanel(
  testCase: Pick<
    PanelCase,
    | 'place'
    | 'initial'
    | 'modelOptions'
    | 'defaultRow'
    | 'launchPending'
    | 'isMobile'
  >,
) {
  modelOptionsResponse = testCase.modelOptions ?? exampleModelOptions
  const choosingDirectory =
    testCase.initial?.selectedDirectory === null ||
    testCase.initial?.selectedDirectory === undefined
  storeInitialDraft(testCase.initial)
  root = createRoot(container)
  act(() => {
    root?.render(
      <PanelHarness
        {...(testCase.defaultRow === undefined
          ? {}
          : { defaultRow: testCase.defaultRow })}
        {...(testCase.isMobile === undefined
          ? {}
          : { isMobile: testCase.isMobile })}
        {...(testCase.launchPending === undefined
          ? {}
          : { launchPending: testCase.launchPending })}
        {...(testCase.place === undefined ? {} : { place: testCase.place })}
      />,
    )
  })
  await vi.waitFor(() => {
    if (choosingDirectory) {
      expect(
        container.querySelector('[aria-label="Directories"] [role="option"]'),
      ).not.toBeNull()
    } else {
      expect(requireRadio('Orbit').textContent.trim()).toBe('Orbit')
      expect(directoryRequestCount).toBeGreaterThan(0)
      expect(currentState?.isLoadingDirectories).toBe(false)
      if ((currentState?.skillSuggestions.length ?? 0) === 0) {
        throw new Error('Expected skill suggestions to load')
      }
    }
  })
}

// The directory search, while open, comes before the message.
function findInput() {
  return container.querySelector<HTMLInputElement | HTMLTextAreaElement>(
    'input[role="combobox"], textarea',
  )
}

function requireInput() {
  const input = findInput()
  if (input === null) throw new Error('The panel input is missing')
  return input
}

function snapshot() {
  const selected = Array.from(
    container.querySelectorAll<HTMLElement>(
      '[role="option"][aria-selected="true"]',
    ),
  ).find((option) => option.closest('[aria-label="Available skills"]') === null)
  const skillList = container.querySelector('[aria-label="Available skills"]')
  const skillOptions = Array.from(
    skillList?.querySelectorAll<HTMLButtonElement>('[role="option"]') ?? [],
  )
  const activeSkill = skillList?.querySelector<HTMLButtonElement>(
    '[role="option"][aria-selected="true"]',
  )
  const selectedOption =
    selected === undefined
      ? null
      : (selected.getAttribute('aria-label') ??
        selected.id.split('-').slice(-2).join('-'))
  return {
    startCalls: start.mock.calls,
    openFormCalls: openForm.mock.calls,
    closeCalls: close.mock.calls,
    inputLabel: findInput()?.getAttribute('aria-label') ?? null,
    inputValue: findInput()?.value ?? null,
    selectedOption,
    checkedValues: Array.from(
      container.querySelectorAll<HTMLElement>(
        '[role="radio"][aria-checked="true"]',
      ),
    ).map((radio) => radio.textContent.trim()),
    ...(skillOptions.length === 0
      ? {}
      : {
          skillOptions: skillOptions.map(
            (option) => option.querySelector('span')?.textContent ?? '',
          ),
          ...(activeSkill === null || activeSkill === undefined
            ? {}
            : {
                activeSkill:
                  activeSkill.querySelector('span')?.textContent ?? '',
              }),
        }),
  }
}

function snapshotWithFields(fields: PanelCase['snapshotFields'] = []) {
  const result = snapshot()
  return {
    ...result,
    ...(fields.includes('attachments')
      ? { attachments: currentState?.attachments.map(({ name }) => name) ?? [] }
      : {}),
    ...(fields.includes('thumbnails')
      ? {
          thumbnails: Array.from(
            container.querySelectorAll<HTMLImageElement>(
              '.composer-attachment-image',
            ),
          ).map(({ alt }) => alt),
        }
      : {}),
    ...(fields.includes('fileChooserOpened') ? { fileChooserOpened } : {}),
    ...(fields.includes('footer') ? { footer: footerSnapshot() } : {}),
    ...(fields.includes('focused')
      ? {
          focused: document.activeElement?.getAttribute('aria-label') ?? null,
        }
      : {}),
    ...(fields.includes('status') ? { status: statusSnapshot() } : {}),
  }
}

function footerSnapshot() {
  const footer = container.querySelector(
    '.new-session-panel-search-attachments',
  )
  const message = footer?.querySelector('[role]')
  return {
    images: Array.from(footer?.querySelectorAll('img') ?? [], ({ alt }) => alt),
    role: message?.getAttribute('role') ?? null,
    text: message?.textContent ?? null,
  }
}

function statusSnapshot() {
  const status = container.querySelector<HTMLElement>('.composer-status')
  return {
    role: status?.getAttribute('role') ?? null,
    text: status?.textContent ?? null,
  }
}

async function key(keys: string) {
  requireInput().focus()
  await userEvent.keyboard(keys)
}

async function pasteFiles(files: File[]) {
  const previousCount = currentState?.attachments.length ?? 0
  const clipboard = new DataTransfer()
  files.forEach((file) => clipboard.items.add(file))
  requireInput().dispatchEvent(
    new ClipboardEvent('paste', {
      bubbles: true,
      clipboardData: clipboard,
    }),
  )
  await vi.waitFor(() => {
    if (
      (currentState?.attachments.length ?? 0) !==
      previousCount + files.length
    )
      throw new Error('Attachments are still being prepared')
  })
}

function fileList(files: File[]) {
  const transfer = new DataTransfer()
  files.forEach((file) => transfer.items.add(file))
  return transfer.files
}

function dispatchKey(init: KeyboardEventInit, keyCode?: number) {
  const event = new KeyboardEvent('keydown', {
    bubbles: true,
    cancelable: true,
    ...init,
  })
  if (keyCode !== undefined)
    Object.defineProperty(event, 'keyCode', { value: keyCode })
  act(() => {
    requireInput().dispatchEvent(event)
  })
  return event
}

function requireElement(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null)
    throw new Error(`Expected element not found: ${selector}`)
  return element
}

function requireFileInput() {
  const input = container.querySelector<HTMLInputElement>('input[type="file"]')
  if (input === null) throw new Error('The file input is missing')
  return input
}

function requireRadio(label: string) {
  const radio = Array.from(
    container.querySelectorAll<HTMLElement>('[role="radio"]'),
  ).find((element) => element.textContent.trim() === label)
  if (radio === undefined) throw new Error(`Expected radio not found: ${label}`)
  return radio
}

function mockApi() {
  return vi.fn<typeof fetch>((input) => {
    const url = new URL(requestUrl(input), window.location.href)
    if (url.pathname === '/api/directories') {
      directoryRequestCount += 1
      lastDirectoryQuery = url.searchParams.get('q') ?? ''
    }
    const body =
      url.pathname === '/api/directories'
        ? {
            directories: exampleSessionDirectories.filter((directory) => {
              const query = url.searchParams.get('q') ?? ''
              return directory.path.toLowerCase().includes(query.toLowerCase())
            }),
          }
        : url.pathname === '/api/model-options'
          ? modelOptionsResponse
          : url.pathname === '/api/skill-suggestions'
            ? {
                skills:
                  skillSuggestionsByEngine[
                    url.searchParams.get('engine') === 'codex'
                      ? 'codex'
                      : 'claude'
                  ],
              }
            : { skills: [] }
    return Promise.resolve(
      new Response(JSON.stringify(body), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    )
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  container = document.createElement('div')
  document.body.append(container)
  start = createStartMock()
  openForm = createCallbackMock()
  close = createCallbackMock()
  modelOptionsResponse = exampleModelOptions
  directoryRequestCount = 0
  lastDirectoryQuery = null
  fileChooserOpened = false
  vi.stubGlobal('fetch', mockApi())
})

afterEach(() => {
  if (root !== null) {
    act(() => currentState?.reset())
    act(() => root?.unmount())
  }
  root = null
  currentState = null
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

const selectedDirectory = exampleSessionDirectories[0] ?? null

it('announces a launch error through the status line', async () => {
  await renderPanel({ initial: { selectedDirectory } })
  act(() => currentState?.setLaunchError('The session could not be started.'))

  expect(statusSnapshot()).toEqual({
    role: 'alert',
    text: 'The session could not be started.',
  })
})

it('shows a directory search failure in the candidate list only', async () => {
  await renderPanel({ initial: { selectedDirectory } })
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() =>
      Promise.resolve(
        Response.json(
          { error: 'Directories could not be loaded.' },
          { status: 500 },
        ),
      ),
    ),
  )
  await act(async () => {
    await userEvent.click(requireElement('[aria-label^="Change directory"]'))
    await userEvent.type(requireInput(), 'x')
  })

  await vi.waitFor(() => {
    const alerts = Array.from(
      container.querySelectorAll('[role="alert"]'),
      (alert) => ({ className: alert.className, text: alert.textContent }),
    )
    expect(alerts).toEqual([
      {
        className: 'session-directory-feedback',
        text: 'Directories could not be loaded.',
      },
    ])
  })
})

const startRequest = (
  engine: SessionEngine = 'claude',
  initialMessage = '',
): LaunchSessionRequest => ({
  directory: selectedDirectory?.path ?? '',
  engine,
  worktree: false,
  initialMessage,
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
      await vi.waitFor(() => {
        expect(lastDirectoryQuery).toBe('service')
      })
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
    name: 'Enter in the iPhone palette opens the + screen',
    isMobile: true,
    action: () => key('{Enter}'),
    expected: {
      startCalls: [],
      openFormCalls: [[]],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Enter in the palette goes on to the form in the same panel',
    action: () => key('{Enter}'),
    snapshotFields: ['focused'],
    expected: {
      focused: 'First message',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Tab does not choose a directory',
    action: () => key('{Tab}'),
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
      dispatchKey({ key: 'Enter', isComposing: true })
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
      dispatchKey({ key: 'Enter' }, 229)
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
    name: 'ArrowDown selects the next skill instead of moving panel rows',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.type(requireInput(), '/de')
      await key('{ArrowDown}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '/de',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      skillOptions: ['/deploy', '/describe'],
      activeSkill: '/describe',
    },
  },
  {
    name: 'Enter inserts the highlighted skill instead of starting a session',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.type(requireInput(), '/de')
      await key('{ArrowDown}{Enter}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '/describe ',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Tab inserts the highlighted skill',
    initial: { selectedDirectory, initialMessage: '/de' },
    action: () => key('{Tab}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '/deploy ',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Escape dismisses skill suggestions without closing the panel',
    initial: { selectedDirectory, initialMessage: '/de' },
    action: () => key('{Escape}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '/de',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Composition Escape keeps the skill suggestions open',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.type(requireInput(), '/de')
      dispatchKey({ key: 'Escape', isComposing: true })
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '/de',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      skillOptions: ['/deploy', '/describe'],
      activeSkill: '/deploy',
    },
  },
  {
    name: 'Codex suggestions appear for a dollar query when Codex is highlighted',
    initial: {
      selectedDirectory,
      engine: 'codex',
    },
    action: async () => {
      await userEvent.type(requireInput(), '$de')
      await key('{ArrowDown}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '$de',
      selectedOption: 'codex-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      skillOptions: ['$develop'],
      activeSkill: '$develop',
    },
  },
  {
    name: 'Slash stays as a directory query while choosing a directory',
    action: async () => {
      await userEvent.type(requireInput(), '/de')
      await vi.waitFor(() => {
        expect(lastDirectoryQuery).toBe('/de')
      })
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '/de',
      selectedOption: null,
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Enter on a Codex option row starts Codex',
    initial: { selectedDirectory, engine: 'codex' },
    defaultRow: 'model',
    action: () => key('{Enter}'),
    expected: {
      startCalls: [[startRequest('codex')]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'codex-model',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      selectedOption: 'claude-worktree',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['on', 'Orbit', 'medium', 'on', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Comet', 'high', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowLeft lowers effort',
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: null, effort: 'high' },
        codex: { model: null, effort: null },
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowDown moves rows after typing a message',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.type(requireInput(), 'task')
      await key('{ArrowDown}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task',
      selectedOption: 'codex-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowUp moves rows after typing a message',
    initial: { selectedDirectory },
    defaultRow: 'worktree',
    action: async () => {
      await userEvent.type(requireInput(), 'task')
      await key('{ArrowUp}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task',
      selectedOption: 'codex-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowRight changes the model after typing a message',
    initial: { selectedDirectory },
    defaultRow: 'model',
    action: async () => {
      await userEvent.type(requireInput(), 'task')
      await key('{ArrowRight}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task',
      selectedOption: 'claude-model',
      checkedValues: ['off', 'Comet', 'high', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'ArrowLeft changes effort after typing a message',
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: null, effort: 'high' },
        codex: { model: null, effort: null },
      },
    },
    defaultRow: 'effort',
    action: async () => {
      await userEvent.type(requireInput(), 'task')
      await key('{ArrowLeft}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task',
      selectedOption: 'claude-effort',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Backspace on an empty message keeps the chosen directory',
    initial: { selectedDirectory },
    action: () => key('{Backspace}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Backspace with text keeps the writing step',
    initial: { selectedDirectory, initialMessage: 'task' },
    action: () => {
      const input = requireInput()
      input.focus()
      input.setSelectionRange(4, 4)
      return key('{Backspace}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'tas',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'IME Enter does not start a session',
    initial: { selectedDirectory },
    action: () => {
      dispatchKey({ key: 'Enter', isComposing: true })
      return Promise.resolve()
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Enter on iPhone inserts a new line instead of starting',
    place: 'pane',
    isMobile: true,
    initial: { selectedDirectory },
    action: () => key('{Enter}'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '\n',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
]

it.each(keyCases)('$name', async (testCase) => {
  await renderPanel(testCase)
  await act(async () => testCase.action())
  expect(snapshotWithFields(testCase.snapshotFields)).toEqual(testCase.expected)
})

it.each([
  {
    name: 'Composition keys are left to the IME while choosing a directory',
    testCase: {},
    keys: ['ArrowDown', 'ArrowUp', 'Enter', 'Tab', 'Escape'],
    expected: {
      inputLabel: 'Directory',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
    },
  },
  {
    name: 'Composition keys are left to the IME while writing a message',
    testCase: {
      initial: { selectedDirectory },
      defaultRow: 'model' as const,
    },
    keys: [
      'ArrowDown',
      'ArrowUp',
      'ArrowLeft',
      'ArrowRight',
      'Backspace',
      'Enter',
      'Escape',
    ],
    expected: {
      inputLabel: 'First message',
      selectedOption: 'claude-model',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
])('$name', async ({ testCase, keys, expected }) => {
  await renderPanel(testCase)

  const events = keys.flatMap((key) => [
    dispatchKey({ key, isComposing: true }),
    dispatchKey({ key }, 229),
  ])

  const outcome = () => ({
    handledKeys: events
      .filter((event) => event.defaultPrevented)
      .map((event) => event.key),
    ...snapshot(),
  })
  expect(outcome()).toEqual({
    handledKeys: [],
    startCalls: [],
    openFormCalls: [],
    closeCalls: [],
    inputValue: '',
    ...expected,
  })
})

it.each([
  {
    name: 'Shift+Enter on iPhone is left to the browser',
    isMobile: true,
    modifiers: { shiftKey: true },
  },
  {
    name: 'Alt+Enter on iPhone is left to the browser',
    isMobile: true,
    modifiers: { altKey: true },
  },
  {
    name: 'Shift+Alt+Enter on PC is left to the browser',
    isMobile: false,
    modifiers: { shiftKey: true, altKey: true },
  },
])('$name', async ({ isMobile, modifiers }) => {
  await renderPanel({ initial: { selectedDirectory }, isMobile })

  const event = dispatchKey({ key: 'Enter', ...modifiers })

  const outcome = () => ({
    defaultPrevented: event.defaultPrevented,
    startCalls: start.mock.calls,
  })
  expect(outcome()).toEqual({ defaultPrevented: false, startCalls: [] })
})

it('The PC option list shows options for both engines', async () => {
  await renderPanel({ initial: { selectedDirectory } })
  expect(
    Array.from(
      container.querySelectorAll('.new-session-option-list h2'),
      (heading) => heading.textContent,
    ),
  ).toEqual(['START WITH', 'CLAUDE CODE OPTIONS', 'CODEX OPTIONS'])
})

it('Pane focuses the directory search when it opens on PC', async () => {
  await renderPanel({ place: 'pane' })
  const snapshot = () => ({
    focused: document.activeElement?.getAttribute('aria-label') ?? null,
  })
  expect(snapshot()).toEqual({ focused: 'Directory' })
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Clicking a Codex model switches the active engine from Claude',
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: null, effort: null },
        codex: { model: 'fixture-model-comet', effort: 'high' },
      },
    },
    action: () =>
      userEvent.click(requireElement('[id$="codex-model"] [role="radio"]')),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'codex-model',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'high'],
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
      checkedValues: ['off', 'Comet', 'high', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Clicking Default stores the default model as null',
    modelOptions: {
      ...exampleModelOptions,
      defaultModel: null,
      defaultEffort: null,
    },
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: 'fixture-model-comet', effort: 'high' },
        codex: { model: null, effort: null },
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
      checkedValues: ['off', 'Default', 'high', 'off', 'Default', 'Default'],
    },
  },
  {
    name: 'Clicking Default stores the default effort as null',
    modelOptions: {
      ...exampleModelOptions,
      defaultEffort: null,
      models: exampleModelOptions.models.map((model, index) =>
        index === 0 ? { ...model, defaultEffort: null } : model,
      ),
    },
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: null, effort: 'high' },
        codex: { model: null, effort: null },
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
      checkedValues: ['off', 'Orbit', 'Default', 'off', 'Orbit', 'Default'],
    },
  },
  {
    name: 'Clicking a directory in the palette goes on to the form in the same panel',
    action: () =>
      userEvent.click(
        requireElement(
          '[aria-label="Select directory /Users/example/work/service"]',
        ),
      ),
    snapshotFields: ['focused'],
    expected: {
      focused: 'First message',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Clicking a directory in the iPhone palette opens the + screen',
    isMobile: true,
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
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Tapping a directory on the iPhone + screen focuses the message',
    place: 'pane',
    isMobile: true,
    action: () =>
      userEvent.click(
        requireElement(
          '[aria-label="Select directory /Users/example/work/service"]',
        ),
      ),
    snapshotFields: ['focused'],
    expected: {
      focused: 'First message',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Composition Escape keeps the directory change open',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.click(requireElement('[aria-label^="Change directory"]'))
      dispatchKey({ key: 'Escape', isComposing: true })
      dispatchKey({ key: 'Escape' }, 229)
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Clicking the Directory field searches over the form',
    initial: { selectedDirectory, initialMessage: 'task' },
    action: () =>
      userEvent.click(requireElement('[aria-label^="Change directory"]')),
    snapshotFields: ['focused'],
    expected: {
      focused: 'Directory',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Escape leaves the directory change without closing the panel',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.click(requireElement('[aria-label^="Change directory"]'))
      await userEvent.keyboard('{Escape}')
    },
    snapshotFields: ['focused'],
    expected: {
      focused: 'Change directory, currently /Users/example/work/service',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Tab leaves the directory change',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.click(requireElement('[aria-label^="Change directory"]'))
      await userEvent.keyboard('{Tab}')
    },
    snapshotFields: ['focused'],
    expected: {
      focused: 'First message',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Hiding the phone keyboard keeps the directory change open',
    isMobile: true,
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.click(requireElement('[aria-label^="Change directory"]'))
      act(() => {
        requireInput().blur()
      })
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Clicking outside the field leaves the directory change',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.click(requireElement('[aria-label^="Change directory"]'))
      await userEvent.click(requireElement('.new-session-panel-key-hints'))
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'Choosing another directory returns to the message',
    initial: { selectedDirectory },
    action: async () => {
      await userEvent.click(requireElement('[aria-label^="Change directory"]'))
      await userEvent.keyboard('{ArrowDown}{Enter}')
    },
    snapshotFields: ['focused'],
    expected: {
      focused: 'First message',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'A launch error survives typing in the directory search',
    initial: { selectedDirectory },
    action: async () => {
      act(() =>
        currentState?.setLaunchError('The session could not be started.'),
      )
      await userEvent.click(requireElement('[aria-label^="Change directory"]'))
      await userEvent.type(requireInput(), 'service')
    },
    snapshotFields: ['status'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: 'service',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      status: { role: 'alert', text: 'The session could not be started.' },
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
    snapshotFields: ['focused'],
    expected: {
      focused: 'Directory',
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
    name: 'Clicking outside closes skill suggestions',
    initial: { selectedDirectory, initialMessage: '/de' },
    action: () =>
      userEvent.click(requireElement('.new-session-panel-key-hints')),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '/de',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
    },
  },
  {
    name: 'pasting an image in the pane shows its thumbnail',
    place: 'pane',
    initial: { selectedDirectory },
    action: () =>
      pasteFiles([
        new File(['fixture image bytes'], 'diagram.png', {
          type: 'image/png',
        }),
      ]),
    snapshotFields: ['attachments', 'thumbnails'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      attachments: ['diagram.png'],
      thumbnails: ['diagram.png'],
    },
  },
  {
    name: 'pasting an image while searching lists it for the first message',
    place: 'pane',
    action: () =>
      pasteFiles([
        new File(['fixture image bytes'], 'diagram.png', {
          type: 'image/png',
        }),
      ]),
    snapshotFields: ['attachments', 'footer'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
      attachments: ['diagram.png'],
      footer: {
        images: ['diagram.png'],
        role: 'status',
        text: 'Added to the first message',
      },
    },
  },
  {
    name: 'an image pasted while searching goes into the first message',
    place: 'pane',
    action: async () => {
      await pasteFiles([
        new File(['fixture image bytes'], 'diagram.png', {
          type: 'image/png',
        }),
      ])
      await key('{Enter}')
    },
    snapshotFields: ['thumbnails'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      thumbnails: ['diagram.png'],
    },
  },
  {
    name: 'the limit error is readable while searching',
    place: 'pane',
    action: () =>
      pasteFiles(
        Array.from(
          { length: 17 },
          (_, index) =>
            new File(['fixture bytes'], `brief-${String(index + 1)}.txt`, {
              type: 'text/plain',
            }),
        ),
      ),
    snapshotFields: ['footer'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '',
      selectedOption: 'Select directory /Users/example/work/service',
      checkedValues: [],
      footer: {
        images: [],
        role: 'alert',
        text: 'brief-17.txt exceeds the limit of 16 attachments per message',
      },
    },
  },
  {
    name: 'the palette accepts a pasted image',
    place: 'palette',
    initial: { selectedDirectory },
    action: () =>
      pasteFiles([
        new File(['fixture image bytes'], 'diagram.png', {
          type: 'image/png',
        }),
      ]),
    snapshotFields: ['attachments', 'thumbnails'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      attachments: ['diagram.png'],
      thumbnails: ['diagram.png'],
    },
  },
  {
    name: '+ opens the file chooser and adds the chosen files',
    place: 'pane',
    initial: { selectedDirectory },
    action: async () => {
      const click = vi
        .spyOn(HTMLInputElement.prototype, 'click')
        .mockImplementation(() => undefined)
      await userEvent.click(requireElement('[aria-label="Add attachment"]'))
      fileChooserOpened = click.mock.calls.length > 0
      const input = requireFileInput()
      Object.defineProperty(input, 'files', {
        configurable: true,
        value: fileList([
          new File(['fixture file'], 'brief.txt', { type: 'text/plain' }),
          new File(['fixture image bytes'], 'diagram.png', {
            type: 'image/png',
          }),
        ]),
      })
      input.dispatchEvent(new Event('change', { bubbles: true }))
      await vi.waitFor(() => {
        if (currentState?.attachments.length !== 2)
          throw new Error('Attachments are still being prepared')
      })
    },
    snapshotFields: ['attachments', 'fileChooserOpened'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      attachments: ['brief.txt', 'diagram.png'],
      fileChooserOpened: true,
    },
  },
  {
    name: '× removes the attachment',
    place: 'pane',
    initial: { selectedDirectory },
    action: async () => {
      await pasteFiles([
        new File(['fixture image bytes'], 'diagram.png', {
          type: 'image/png',
        }),
      ])
      await userEvent.click(requireElement('[aria-label="Remove diagram.png"]'))
    },
    snapshotFields: ['attachments', 'thumbnails'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      attachments: [],
      thumbnails: [],
    },
  },
  {
    name: 'the limit error is announced as an alert',
    place: 'pane',
    initial: { selectedDirectory },
    action: () =>
      pasteFiles(
        Array.from(
          { length: 17 },
          (_, index) =>
            new File(['fixture bytes'], `brief-${String(index + 1)}.txt`, {
              type: 'text/plain',
            }),
        ),
      ),
    snapshotFields: ['status'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: 'claude-engine',
      checkedValues: ['off', 'Orbit', 'medium', 'off', 'Orbit', 'medium'],
      status: {
        role: 'alert',
        text: 'brief-17.txt exceeds the limit of 16 attachments per message',
      },
    },
  },
]

it.each(clickCases)('$name', async (testCase) => {
  await renderPanel(testCase)
  await act(async () => testCase.action())
  // A directory search typed by the action may still be in flight.
  await vi.waitFor(() => {
    if (currentState?.isLoadingDirectories !== false) {
      throw new Error('Directories are still loading')
    }
  })
  expect(snapshotWithFields(testCase.snapshotFields)).toEqual(testCase.expected)
})
