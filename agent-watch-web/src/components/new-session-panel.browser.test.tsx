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
  SessionModelOptions,
} from '#new-session-api'
import {
  emptyNewSessionDraftFields,
  encodeNewSessionDraft,
  NEW_SESSION_DRAFT_STORAGE_KEY,
  type NewSessionDraftFields,
} from '#new-session-draft'
import type { NewSessionModelSelection } from '#new-session-selection'
import type {
  NewSessionStartFrom,
  StartFromBranch,
  StartFromPullRequest,
} from '#new-session-start-from-model'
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
  startFrom?: NewSessionStartFrom
  initialMessage?: string
  restoredAt?: string
}

type PanelCase = {
  name: string
  place?: 'palette' | 'pane'
  initial?: PanelInitial
  modelOptions?: ModelOptionsResponse
  launchPending?: boolean
  // The session stays in the launching state once started.
  startLaunches?: boolean
  isMobile?: boolean
  action: () => Promise<void>
  expected: {
    startCalls: unknown[]
    openFormCalls: unknown[]
    closeCalls: unknown[]
    inputLabel: string | null
    inputValue: string | null
    selectedOption: string | null
    // Engine, Model, Effort, and whether Start from uses a worktree (on/off).
    settings: (string | null)[]
    selection?: (string | null)[]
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
    | 'selection'
  )[]
}

type ModelOptionsResponse = SessionModelOptions | 'loading' | 'failed'

let container: HTMLDivElement
let root: Root | null = null
let currentState: NewSessionState | null = null
let directoryRequestCount = 0
let lastDirectoryPath: string | null = null
let pathCheckPending = false
let failingDirectoryRequests = 0
let pathMatches: SessionDirectory[] = []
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
let modelOptionsResponse: ModelOptionsResponse = exampleModelOptions
let setLaunchPending: (pending: boolean) => void = () => undefined

function PanelHarness({
  place = 'palette',
  launchPending = false,
  startLaunches = false,
  isMobile = false,
}: Pick<PanelCase, 'place' | 'launchPending' | 'startLaunches' | 'isMobile'>) {
  const state = useNewSession(true)
  currentState = state
  const [pending, setPending] = useState(launchPending)
  setLaunchPending = setPending

  return (
    <NewSessionPanel
      {...(place === 'palette' ? { place, onOpenForm: openForm } : { place })}
      isMobile={isMobile}
      {...(place === 'pane' ? { autoFocus: !isMobile } : {})}
      launchPending={pending}
      onClose={close}
      onStart={(request) => {
        start(request)
        if (startLaunches) setPending(true)
      }}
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
    startFrom: initial?.startFrom ?? { kind: 'no-worktree' },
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
    | 'launchPending'
    | 'startLaunches'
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
        {...(testCase.startLaunches === undefined
          ? {}
          : { startLaunches: testCase.startLaunches })}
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
      const engines = Object.values(currentState?.engineOptions ?? {})
      if (modelOptionsResponse === 'failed') {
        expect(engines.map(({ error }) => error !== null)).toEqual([true, true])
      } else if (modelOptionsResponse !== 'loading') {
        expect(
          engines.map(({ modelOptions }) => modelOptions !== null),
        ).toEqual([true, true])
      }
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

function settingValues() {
  const startFromField = container.querySelector(
    '.new-session-start-from-field',
  )
  const startFrom = currentState?.startFrom
  if (startFromField === null || startFrom === undefined) return []
  const worktree = startFrom.kind === 'no-worktree' ? 'off' : 'on'
  return [
    ...Array.from(
      container.querySelectorAll('.new-session-setting-value'),
      (value) =>
        value.querySelector('select')?.selectedOptions[0]?.textContent ??
        value.textContent,
    ),
    worktree,
  ]
}

function controlName(element: Element) {
  return (
    element.getAttribute('aria-label') ??
    element.closest('label')?.textContent ??
    element.textContent
  )
}

function focusedName() {
  const element = document.activeElement
  if (element === null || element === document.body) return null
  return controlName(element)
}

function snapshot() {
  const skillList = container.querySelector('[aria-label="Available skills"]')
  const skillOptions = Array.from(
    skillList?.querySelectorAll<HTMLButtonElement>('[role="option"]') ?? [],
  )
  const activeSkill = skillList?.querySelector<HTMLButtonElement>(
    '[role="option"][aria-selected="true"]',
  )
  const selectedOption =
    container
      .querySelector(
        '[aria-label="Directories"] [role="option"][aria-selected="true"]',
      )
      ?.getAttribute('aria-label') ?? null
  return {
    startCalls: start.mock.calls,
    openFormCalls: openForm.mock.calls,
    closeCalls: close.mock.calls,
    inputLabel: findInput()?.getAttribute('aria-label') ?? null,
    inputValue: findInput()?.value ?? null,
    selectedOption,
    settings: settingValues(),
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
    ...(fields.includes('focused') ? { focused: focusedName() } : {}),
    ...(fields.includes('status') ? { status: statusSnapshot() } : {}),
    ...(fields.includes('selection')
      ? {
          selection: [
            currentState?.engineOptions.claude.selectedModel ?? null,
            currentState?.engineOptions.claude.selectedEffort ?? null,
          ],
        }
      : {}),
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

// Select lists are portaled out of the container, and a closed one stays in the
// DOM, hidden.
const listOptions = () =>
  Array.from(
    document.querySelectorAll<HTMLElement>(
      '[data-slot="select-content"] [role="option"]',
    ),
  ).filter((option) => option.checkVisibility())

async function findOption(label: string) {
  return vi.waitFor(() => {
    const option = listOptions().find(
      ({ textContent }) => textContent === label,
    )
    if (option === undefined) throw new Error(`Expected option: ${label}`)
    return option
  })
}

async function waitForListToClose() {
  await vi.waitFor(() => {
    expect(listOptions()).toEqual([])
  })
}

async function chooseSetting(setting: string, label: string) {
  await userEvent.click(requireElement(`[aria-label="${setting}"]`))
  await userEvent.click(await findOption(label))
  await waitForListToClose()
}

async function highlight(label: string) {
  await vi.waitFor(() => {
    expect(
      listOptions().find((option) => option.hasAttribute('data-highlighted'))
        ?.textContent,
    ).toBe(label)
  })
}

function mockApi() {
  return vi.fn<typeof fetch>((input) => {
    const url = new URL(requestUrl(input), window.location.href)
    if (url.pathname === '/api/directories') {
      directoryRequestCount += 1
      const path = url.searchParams.get('path')
      if (path !== null) {
        lastDirectoryPath = path
        return pathCheckPending
          ? new Promise<Response>(() => undefined)
          : Promise.resolve(Response.json({ directories: pathMatches }))
      }
      if (failingDirectoryRequests > 0) {
        failingDirectoryRequests -= 1
        return Promise.resolve(
          Response.json(
            { error: 'Directories could not be loaded.' },
            { status: 500 },
          ),
        )
      }
    }
    if (url.pathname === '/api/model-options') {
      if (modelOptionsResponse === 'loading') {
        return new Promise<Response>(() => undefined)
      }
      if (modelOptionsResponse === 'failed') {
        return Promise.resolve(
          Response.json({ error: 'Fixture failure' }, { status: 503 }),
        )
      }
    }
    const body =
      url.pathname === '/api/directories'
        ? // All recent, so that an empty search lists several rows.
          {
            directories: exampleSessionDirectories.map((directory) => ({
              ...directory,
              source: 'recent',
            })),
          }
        : url.pathname === '/api/model-options'
          ? modelOptionsResponse
          : url.pathname === '/api/branches'
            ? { branches: startFromBranches }
            : url.pathname === '/api/pull-requests'
              ? { pullRequests: startFromPullRequests }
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
  lastDirectoryPath = null
  pathCheckPending = false
  failingDirectoryRequests = 0
  pathMatches = []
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
const startFromBranches: StartFromBranch[] = [
  {
    name: 'feature/sample-payload',
    lastCommittedAt: '2026-05-06T11:00:00Z',
    hasWorktree: true,
    sessionIds: [],
  },
  {
    name: 'feature/sample-sharing',
    lastCommittedAt: '2026-05-05T10:00:00Z',
    hasWorktree: true,
    sessionIds: ['session-example-one'],
  },
]
const startFromPullRequests: StartFromPullRequest[] = [
  {
    number: 23,
    title: 'Review a sample payload',
    url: 'https://github.com/example/repository/pull/23',
    branch: 'feature/sample-payload',
    isDraft: false,
    updatedAt: '2026-05-06T11:30:00Z',
  },
]
const claudeSettings = [
  'Claude Code',
  'Orbit (default)',
  'medium (default)',
  'off',
]
const codexSettings = ['Codex', 'Orbit (default)', 'medium (default)', 'off']

async function findStartFromOption(label: string) {
  return vi.waitFor(() => {
    const option = Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.new-session-start-from-option',
      ),
    ).find(({ textContent }) => textContent.includes(label))
    if (option === undefined)
      throw new Error(`Expected Start from option: ${label}`)
    return option
  })
}

it.each([
  {
    name: 'desktop PR',
    isMobile: false,
    choice: 'Review a sample payload',
    branch: 'feature/sample-payload',
  },
  {
    name: 'desktop branch shared with another session',
    isMobile: false,
    choice: 'feature/sample-sharing',
    branch: 'feature/sample-sharing',
  },
  {
    name: 'iPhone PR',
    isMobile: true,
    choice: 'Review a sample payload',
    branch: 'feature/sample-payload',
  },
  {
    name: 'iPhone branch shared with another session',
    isMobile: true,
    choice: 'feature/sample-sharing',
    branch: 'feature/sample-sharing',
  },
])(
  'starts from a $name through NewSessionPanel',
  async ({ isMobile, choice, branch }) => {
    await renderPanel({
      place: 'pane',
      initial: { selectedDirectory },
      isMobile,
    })
    await userEvent.click(
      requireElement('[aria-label="Change what to start from"]'),
    )
    await userEvent.click(await findStartFromOption(choice))
    await userEvent.click(requireElement('[aria-label="Start session"]'))

    await vi.waitFor(() => {
      expect(start.mock.calls).toEqual([
        [{ ...startRequest(), worktree: true, branch }],
      ])
    })
  },
)

it('announces a launch error through the status line', async () => {
  await renderPanel({ initial: { selectedDirectory } })
  act(() => currentState?.setLaunchError('The session could not be started.'))

  expect(statusSnapshot()).toEqual({
    role: 'alert',
    text: 'The session could not be started.',
  })
})

it('shows a directory load failure in the list only and loads again on input', async () => {
  failingDirectoryRequests = 1
  await renderPanel({ initial: { selectedDirectory } })
  await act(async () => {
    await userEvent.click(requireElement('[aria-label^="Change directory"]'))
  })
  const snapshot = () => ({
    alerts: Array.from(
      container.querySelectorAll('[role="alert"]'),
      (alert) => ({ className: alert.className, text: alert.textContent }),
    ),
    options: Array.from(
      container.querySelectorAll('[aria-label="Directories"] [role="option"]'),
      (option) => option.getAttribute('aria-label'),
    ),
  })

  expect(snapshot()).toEqual({
    alerts: [
      {
        className: 'session-directory-feedback',
        text: 'Directories could not be loaded.',
      },
    ],
    options: [],
  })

  await act(async () => {
    await userEvent.type(requireInput(), 'service')
  })

  await vi.waitFor(() => {
    expect(snapshot()).toEqual({
      alerts: [],
      options: ['Select directory /Users/example/work/service'],
    })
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
      settings: [],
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
      settings: [],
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
      settings: [],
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      settings: [],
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
      settings: [],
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
      settings: [],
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
      settings: [],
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
      settings: [],
    },
  },
  {
    name: 'ArrowDown selects the next skill',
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
      skillOptions: ['/deploy', '/describe'],
      activeSkill: '/deploy',
    },
  },
  {
    name: 'Codex suggestions appear for a dollar query when Codex is selected',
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
      selectedOption: null,
      settings: codexSettings,
      skillOptions: ['$develop'],
      activeSkill: '$develop',
    },
  },
  {
    name: 'Slash stays as a directory query while choosing a directory',
    action: async () => {
      await userEvent.type(requireInput(), '/de')
      await vi.waitFor(() => {
        expect(lastDirectoryPath).toBe('/de')
      })
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Directory',
      inputValue: '/de',
      selectedOption: null,
      settings: [],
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
      selectedOption: null,
      settings: claudeSettings,
    },
  },
  {
    name: 'Enter starts Codex while Codex is selected',
    initial: { selectedDirectory, engine: 'codex' },
    action: () => key('{Enter}'),
    expected: {
      startCalls: [[startRequest('codex')]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: codexSettings,
    },
  },
  {
    name: 'Arrows move the caret in the message',
    initial: { selectedDirectory, initialMessage: 'task' },
    action: () => {
      const input = requireInput()
      input.focus()
      input.setSelectionRange(4, 4)
      return key('{ArrowLeft}{ArrowLeft}x')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'taxsk',
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      settings: [],
    },
  },
  {
    name: 'Composition keys are left to the IME while writing a message',
    testCase: {
      initial: { selectedDirectory },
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
      selectedOption: null,
      settings: claudeSettings,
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

it('Pane focuses the directory search when it opens on PC', async () => {
  await renderPanel({ place: 'pane' })
  const snapshot = () => ({
    focused: document.activeElement?.getAttribute('aria-label') ?? null,
  })
  expect(snapshot()).toEqual({ focused: 'Directory' })
})

const clickCases: PanelCase[] = [
  {
    name: 'Switching the engine shows its own model and keeps the message',
    initial: {
      selectedDirectory,
      initialMessage: 'task',
      selections: {
        claude: { model: null, effort: null },
        codex: { model: 'fixture-model-comet', effort: 'high' },
      },
    },
    action: () => chooseSetting('Engine', 'Codex'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task',
      selectedOption: null,
      settings: ['Codex', 'Comet', 'high (default)', 'off'],
    },
  },
  {
    name: 'Switching the engine keeps the attached image',
    initial: { selectedDirectory },
    action: async () => {
      await pasteFiles([
        new File(['fixture image bytes'], 'diagram.png', { type: 'image/png' }),
      ])
      await chooseSetting('Engine', 'Codex')
    },
    snapshotFields: ['attachments', 'thumbnails'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: codexSettings,
      attachments: ['diagram.png'],
      thumbnails: ['diagram.png'],
    },
  },
  {
    name: 'Choosing a model moves effort to its default',
    initial: { selectedDirectory },
    action: () => chooseSetting('Model', 'Comet'),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: ['Claude Code', 'Comet', 'high (default)', 'off'],
    },
  },
  {
    name: 'a failed model list shows Default for model and effort',
    initial: { selectedDirectory },
    modelOptions: 'failed',
    action: () => Promise.resolve(),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: ['Claude Code', 'Default', 'Default', 'off'],
    },
  },
  {
    name: 'model and effort show loading until the list arrives',
    initial: { selectedDirectory },
    modelOptions: 'loading',
    action: () => Promise.resolve(),
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: ['Claude Code', 'Loading…', 'Loading…', 'off'],
    },
  },
  {
    name: 'Enter on Start from opens its choices without starting a session',
    initial: { selectedDirectory },
    action: async () => {
      requireElement('[aria-label="Change what to start from"]').focus()
      await userEvent.keyboard('{Enter}')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Start from',
      inputValue: '',
      selectedOption: null,
      settings: claudeSettings,
    },
  },
  {
    name: 'Space on Start from opens its choices without changing the selection',
    initial: { selectedDirectory },
    action: async () => {
      requireElement('[aria-label="Change what to start from"]').focus()
      await userEvent.keyboard(' ')
    },
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'Start from',
      inputValue: '',
      selectedOption: null,
      settings: ['Claude Code', 'Orbit (default)', 'medium (default)', 'off'],
    },
  },
  {
    name: 'the send button starts the session',
    initial: { selectedDirectory },
    action: () =>
      userEvent.click(requireElement('[aria-label="Start session"]')),
    expected: {
      startCalls: [[startRequest()]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: claudeSettings,
    },
  },
  {
    name: 'Escape closes the panel after the send button started the session',
    initial: { selectedDirectory },
    startLaunches: true,
    action: async () => {
      await userEvent.click(requireElement('[aria-label="Start session"]'))
      await userEvent.keyboard('{Escape}')
    },
    snapshotFields: ['status'],
    expected: {
      startCalls: [[startRequest()]],
      openFormCalls: [],
      closeCalls: [[]],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: claudeSettings,
      status: { role: 'status', text: 'Waiting for session feed…' },
    },
  },
  {
    name: 'a failed launch keeps the message and focuses it again',
    initial: { selectedDirectory, initialMessage: 'task' },
    startLaunches: true,
    action: async () => {
      await userEvent.click(requireElement('[aria-label="Start session"]'))
      act(() => {
        currentState?.setLaunchError('The session could not be started.')
        setLaunchPending(false)
      })
    },
    snapshotFields: ['focused', 'status'],
    expected: {
      startCalls: [[startRequest('claude', 'task')]],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: 'task',
      selectedOption: null,
      settings: claudeSettings,
      focused: 'First message',
      status: { role: 'alert', text: 'The session could not be started.' },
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
    action: () => chooseSetting('Model', 'Default'),
    snapshotFields: ['selection'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: ['Claude Code', 'Default', 'high', 'off'],
      selection: [null, 'high'],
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
    action: () => chooseSetting('Effort', 'Default'),
    snapshotFields: ['selection'],
    expected: {
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: ['Claude Code', 'Orbit (default)', 'Default', 'off'],
      selection: [null, null],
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      settings: claudeSettings,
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
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      focused: 'Change what to start from',
      startCalls: [],
      openFormCalls: [],
      closeCalls: [],
      inputLabel: 'First message',
      inputValue: '',
      selectedOption: null,
      settings: claudeSettings,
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
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      settings: claudeSettings,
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
      settings: [],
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      settings: [],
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
      selectedOption: null,
      settings: claudeSettings,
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
      settings: [],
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
      selectedOption: null,
      settings: claudeSettings,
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
      await userEvent.click(requireElement('[aria-label="Attach files"]'))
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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
      selectedOption: null,
      settings: claudeSettings,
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

it('Enter chooses nothing while a typed path is being checked', async () => {
  pathCheckPending = true
  await renderPanel({})

  // It also matches a candidate, which must not be chosen in the meantime.
  await act(async () => {
    await userEvent.type(requireInput(), '/service')
    await userEvent.keyboard('{Enter}')
  })

  const snapshot = () => ({
    selected: currentState?.selectedDirectory,
    loading: currentState?.isLoadingDirectories,
  })
  expect(snapshot()).toEqual({ selected: null, loading: true })
})

it('Enter chooses the directory at a typed path once it is checked', async () => {
  const typed = { path: '/service', source: 'path' as const }
  pathMatches = [typed]
  await renderPanel({})
  const options = () =>
    Array.from(
      container.querySelectorAll('[aria-label="Directories"] [role="option"]'),
      (option) => option.getAttribute('aria-label'),
    )

  await act(async () => {
    await userEvent.type(requireInput(), '/service')
  })
  await vi.waitFor(() => {
    expect(options()).toEqual(['Select directory /service'])
  })
  await act(async () => {
    await userEvent.keyboard('{Enter}')
  })

  expect(currentState?.selectedDirectory).toEqual(typed)
})

const places = [{ place: 'palette' as const }, { place: 'pane' as const }]

it.each(places)(
  'choosing an engine by keyboard does not start a session: $place',
  async ({ place }) => {
    await renderPanel({ place, initial: { selectedDirectory } })

    await act(async () => {
      requireElement('[aria-label="Engine"]').focus()
      await userEvent.keyboard(' ')
      await highlight('Claude Code')
      await userEvent.keyboard('{ArrowDown}')
      await highlight('Codex')
      await userEvent.keyboard('{Enter}')
      await waitForListToClose()
    })

    const outcome = () => ({
      startCalls: start.mock.calls,
      settings: settingValues(),
      focused: focusedName(),
    })
    await vi.waitFor(() => {
      expect(outcome()).toEqual({
        startCalls: [],
        settings: codexSettings,
        focused: 'Engine',
      })
    })
  },
)

it.each(places)(
  'Escape closes an open list before it closes the panel: $place',
  async ({ place }) => {
    await renderPanel({ place, initial: { selectedDirectory } })

    await act(async () => {
      requireElement('[aria-label="Model"]').focus()
      await userEvent.keyboard(' ')
      await highlight('Orbit (default)')
      await userEvent.keyboard('{Escape}')
      await waitForListToClose()
    })
    const closeCallsAfterList = close.mock.calls.length
    await act(async () => {
      requireElement('[aria-label="Model"]').focus()
      await userEvent.keyboard('{Escape}')
    })

    const outcome = () => ({
      closeCallsAfterList,
      closeCalls: close.mock.calls.length,
      startCalls: start.mock.calls,
    })
    expect(outcome()).toEqual({
      closeCallsAfterList: 0,
      closeCalls: 1,
      startCalls: [],
    })
  },
)

it.each(places)(
  'letters typed on a setting or its list reach no window shortcut: $place',
  async ({ place }) => {
    await renderPanel({ place, initial: { selectedDirectory } })
    const reached: string[] = []
    const record = (event: KeyboardEvent) => {
      if (event.key.length === 1 && event.key !== ' ') reached.push(event.key)
    }
    window.addEventListener('keydown', record)

    await act(async () => {
      requireElement('[aria-label="Model"]').focus()
      await userEvent.keyboard('jk/')
      await userEvent.keyboard(' ')
      await highlight('Orbit (default)')
      await userEvent.keyboard('jk')
    })
    window.removeEventListener('keydown', record)

    expect(reached).toEqual([])
  },
)

const openFailedModel = async () => {
  requireElement('[aria-label="Model"]').focus()
  await userEvent.keyboard('{Enter}')
  await vi.waitFor(() => {
    expect(document.querySelector('.new-session-model-failed')).not.toBeNull()
  })
}

it('Retry restores the saved model and keeps focus on Model', async () => {
  await renderPanel({
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: 'fixture-model-comet', effort: 'high' },
        codex: { model: null, effort: null },
      },
    },
    modelOptions: 'failed',
  })
  const failure = () => ({
    reason:
      document.querySelector('.new-session-model-failed p')?.textContent ??
      null,
    focused: focusedName(),
    settings: settingValues(),
  })

  await act(openFailedModel)
  const opened = failure()
  await act(async () => {
    await userEvent.keyboard('{Tab}')
  })
  const tabbed = focusedName()
  modelOptionsResponse = exampleModelOptions
  await act(async () => {
    await userEvent.keyboard('{Enter}')
  })

  const history = () => ({ opened, tabbed, retried: failure() })
  await vi.waitFor(() => {
    expect(history()).toEqual({
      opened: {
        reason: 'Could not load models. Starts with the default model.',
        focused: 'Model',
        settings: ['Claude Code', 'Default', 'Default', 'off'],
      },
      tabbed: 'Retry',
      retried: {
        reason: null,
        focused: 'Model',
        settings: ['Claude Code', 'Comet', 'high (default)', 'off'],
      },
    })
  })
})

const unlistedDefaultOptions = {
  ...exampleModelOptions,
  defaultModel: 'fixture-model-nova',
}
const unknownDefaultOptions = {
  ...exampleModelOptions,
  defaultModel: null,
  defaultEffort: null,
}

it.each([
  {
    name: 'the listed default model',
    modelOptions: exampleModelOptions,
    claude: { model: 'fixture-model-comet', effort: null },
    setting: 'Model',
    choice: 'Orbit (default)',
    before: ['Claude Code', 'Comet', 'high (default)', 'off'],
    options: ['Orbit (default)', 'Comet'],
    after: claudeSettings,
    selection: [null, null],
  },
  {
    name: 'the listed default effort',
    modelOptions: exampleModelOptions,
    claude: { model: null, effort: 'high' },
    setting: 'Effort',
    choice: 'medium (default)',
    before: ['Claude Code', 'Orbit (default)', 'high', 'off'],
    options: ['low', 'medium (default)', 'high'],
    after: claudeSettings,
    selection: [null, null],
  },
  {
    name: 'a default model missing from the list',
    modelOptions: unlistedDefaultOptions,
    claude: { model: 'fixture-model-comet', effort: null },
    setting: 'Model',
    choice: 'fixture-model-nova (default)',
    before: ['Claude Code', 'Comet', 'high (default)', 'off'],
    options: ['fixture-model-nova (default)', 'Orbit', 'Comet'],
    // "medium" is not an effort of every listed model.
    after: ['Claude Code', 'fixture-model-nova (default)', 'Default', 'off'],
    selection: [null, null],
  },
  {
    name: 'the Default effort of a model without efforts',
    modelOptions: {
      ...exampleModelOptions,
      models: exampleModelOptions.models.map((model) => ({
        ...model,
        efforts: [],
      })),
    },
    claude: { model: 'fixture-model-comet', effort: null },
    setting: 'Effort',
    choice: 'Default',
    before: ['Claude Code', 'Comet', 'Default', 'off'],
    options: ['Default'],
    after: ['Claude Code', 'Comet', 'Default', 'off'],
    selection: ['fixture-model-comet', null],
  },
  {
    name: 'the Default model when the default is unknown',
    modelOptions: unknownDefaultOptions,
    claude: { model: 'fixture-model-comet', effort: null },
    setting: 'Model',
    choice: 'Default',
    before: ['Claude Code', 'Comet', 'high (default)', 'off'],
    options: ['Default', 'Orbit', 'Comet'],
    after: ['Claude Code', 'Default', 'Default', 'off'],
    selection: [null, null],
  },
  {
    name: 'the Default effort when the default is unknown',
    modelOptions: unknownDefaultOptions,
    claude: { model: null, effort: 'high' },
    setting: 'Effort',
    choice: 'Default',
    before: ['Claude Code', 'Default', 'high', 'off'],
    options: ['Default', 'low', 'high'],
    after: ['Claude Code', 'Default', 'Default', 'off'],
    selection: [null, null],
  },
])('lists and stores $name', async (testCase) => {
  await renderPanel({
    initial: {
      selectedDirectory,
      selections: {
        claude: testCase.claude,
        codex: { model: null, effort: null },
      },
    },
    modelOptions: testCase.modelOptions,
  })
  const before = settingValues()

  await act(async () => {
    await userEvent.click(requireElement(`[aria-label="${testCase.setting}"]`))
    await findOption(testCase.choice)
  })
  const options = listOptions().map((option) => option.textContent)
  await act(async () => {
    await userEvent.click(await findOption(testCase.choice))
    await waitForListToClose()
  })

  const outcome = () => ({
    before,
    options,
    after: settingValues(),
    selection: [
      currentState?.engineOptions.claude.selectedModel,
      currentState?.engineOptions.claude.selectedEffort,
    ],
  })
  expect(outcome()).toEqual({
    before: testCase.before,
    options: testCase.options,
    after: testCase.after,
    selection: testCase.selection,
  })
})

it('lists the marked defaults in the iPhone selects', async () => {
  await renderPanel({
    place: 'pane',
    isMobile: true,
    initial: { selectedDirectory },
    modelOptions: unlistedDefaultOptions,
  })
  const listed = (setting: string) =>
    Array.from(
      container.querySelectorAll(`select[aria-label="${setting}"] option`),
      (option) => option.textContent,
    )

  const outcome = () => ({ model: listed('Model'), effort: listed('Effort') })
  expect(outcome()).toEqual({
    model: ['fixture-model-nova (default)', 'Orbit', 'Comet'],
    effort: ['Default', 'low', 'high'],
  })
})

it('starts with the default model while the model list is unavailable', async () => {
  await renderPanel({
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: 'fixture-model-comet', effort: 'high' },
        codex: { model: null, effort: null },
      },
    },
    modelOptions: 'failed',
  })

  await act(async () => key('{Enter}'))

  expect(start.mock.calls).toEqual([[startRequest()]])
})

it('starts with the settings picked from the iPhone selects', async () => {
  await renderPanel({
    place: 'pane',
    isMobile: true,
    initial: { selectedDirectory },
  })
  const pick = (setting: string, value: string) =>
    act(async () => {
      await userEvent.selectOptions(
        requireElement(`[aria-label="${setting}"]`),
        value,
      )
    })

  await pick('Engine', 'codex')
  await pick('Model', 'fixture-model-comet')
  await pick('Effort', 'low')
  await act(async () => {
    await userEvent.click(requireElement('[aria-label="Start session"]'))
  })

  const outcome = () => ({
    settings: settingValues(),
    startCalls: start.mock.calls,
  })
  expect(outcome()).toEqual({
    settings: ['Codex', 'Comet', 'low', 'off'],
    startCalls: [
      [
        {
          ...startRequest('codex'),
          model: 'fixture-model-comet',
          reasoningEffort: 'low',
        },
      ],
    ],
  })
})

it('sends no effort for a chosen model whose default effort is unknown', async () => {
  await renderPanel({
    initial: {
      selectedDirectory,
      selections: {
        claude: { model: 'fixture-model-comet', effort: null },
        codex: { model: null, effort: null },
      },
    },
    modelOptions: {
      ...exampleModelOptions,
      models: exampleModelOptions.models.map((model) => ({
        ...model,
        defaultEffort: null,
      })),
    },
  })

  await act(async () => key('{Enter}'))

  expect(start.mock.calls).toEqual([
    [{ ...startRequest(), model: 'fixture-model-comet' }],
  ])
})

// Gives the form a height its long message overflows.
function shrinkScroller() {
  const scroller = requireElement('.new-session-panel-body')
  Object.assign(scroller.style, {
    flex: 'none',
    height: '300px',
    overflowY: 'auto',
  })
  return scroller
}

const longMessage = 'line\n'.repeat(40)

it('keeps the scroll position while the message field is resized', async () => {
  await renderPanel({
    initial: { selectedDirectory, initialMessage: longMessage },
  })
  requireInput().blur()
  const scroller = shrinkScroller()
  scroller.scrollTop = 100

  act(() => {
    currentState?.setInitialMessage(`${longMessage}more`)
  })

  expect(scroller.scrollTop).toBe(100)
})

it('keeps the skill list inside the form when little room is above', async () => {
  await renderPanel({
    initial: { selectedDirectory, initialMessage: `${longMessage}/de` },
  })
  const scroller = shrinkScroller()
  const input = requireInput()
  input.setSelectionRange(input.value.length, input.value.length)

  await act(async () => key('p'))

  const list = requireElement('[aria-label="Available skills"]')
  expect(
    list.getBoundingClientRect().top >= scroller.getBoundingClientRect().top,
  ).toBe(true)
})

it('disables the form while the session is launching', async () => {
  await renderPanel({ initial: { selectedDirectory }, launchPending: true })

  expect(
    Array.from(
      container.querySelectorAll<
        HTMLButtonElement | HTMLInputElement | HTMLTextAreaElement
      >(
        '.new-session-panel-form button, .new-session-panel-form input:not([type="file"]):not([aria-hidden]), .new-session-panel-form textarea',
      ),
      (control) => [controlName(control), control.matches(':disabled')],
    ),
  ).toEqual([
    ['Change directory, currently /Users/example/work/service', true],
    ['Change what to start from', true],
    ['First message', true],
    ['Attach files', true],
    ['Engine', true],
    ['Model', true],
    ['Effort', true],
    ['Vibe mode', true],
    ['Start session', true],
    ['Clear', true],
  ])
})

function disabledControls() {
  return [
    '.new-session-start-from-field',
    ...['First message', 'Engine', 'Model', 'Effort', 'Start session'].map(
      (name) => `[aria-label="${name}"]`,
    ),
  ].map((selector) => requireElement(selector).matches(':disabled'))
}

const clickStart = () =>
  act(async () => {
    await userEvent.click(requireElement('[aria-label="Start session"]'))
  })

const textFile = () =>
  new File(['fixture bytes'], 'brief.txt', { type: 'text/plain' })

it.each(places)(
  'locks the form while attachments are prepared for a launch: $place',
  async ({ place }) => {
    await renderPanel({ place, initial: { selectedDirectory } })
    await act(async () => pasteFiles([textFile()]))
    vi.spyOn(Blob.prototype, 'arrayBuffer').mockReturnValue(
      new Promise(() => undefined),
    )

    await clickStart()
    const preparing = {
      disabled: disabledControls(),
      status: statusSnapshot(),
    }
    await act(async () => {
      await userEvent.keyboard('{Escape}')
    })

    const outcome = () => ({
      preparing,
      startCalls: start.mock.calls,
      closeCalls: close.mock.calls,
    })
    expect(outcome()).toEqual({
      preparing: {
        disabled: [true, true, true, true, true, true],
        status: { role: 'status', text: 'Preparing attachments…' },
      },
      startCalls: [],
      closeCalls: [[]],
    })
  },
)

it.each(places)(
  'focuses the message again when preparing a launch fails: $place',
  async ({ place }) => {
    await renderPanel({ place, initial: { selectedDirectory } })
    await act(async () => pasteFiles([textFile()]))
    let fail: (error: Error) => void = () => undefined
    vi.spyOn(Blob.prototype, 'arrayBuffer').mockReturnValue(
      new Promise((_, reject) => {
        fail = reject
      }),
    )

    await clickStart()
    await act(() => {
      fail(new Error('The file could not be read.'))
      return Promise.resolve()
    })

    const outcome = () => ({
      startCalls: start.mock.calls,
      focused: focusedName(),
      status: statusSnapshot(),
    })
    await vi.waitFor(() => {
      expect(outcome()).toEqual({
        startCalls: [],
        focused: 'First message',
        status: { role: 'alert', text: 'The file could not be read.' },
      })
    })
  },
)

it('keeps the form editable but does not start while an image is processed', async () => {
  await renderPanel({ initial: { selectedDirectory } })
  // An image that never loads keeps the attachment in processing.
  const images: HTMLImageElement[] = []
  vi.spyOn(HTMLImageElement.prototype, 'src', 'set').mockImplementation(
    function (this: HTMLImageElement) {
      images.push(this)
    },
  )
  const clipboard = new DataTransfer()
  clipboard.items.add(
    new File(['fixture image bytes'], 'diagram.png', { type: 'image/png' }),
  )
  await act(() => {
    requireInput().dispatchEvent(
      new ClipboardEvent('paste', {
        bubbles: true,
        clipboardData: clipboard,
      }),
    )
    return Promise.resolve()
  })
  await vi.waitFor(() => {
    expect(images.length).toBe(1)
  })

  await act(async () => key('{Enter}'))
  const snapshot = () => ({
    disabled: disabledControls(),
    status: statusSnapshot(),
    startCalls: start.mock.calls.length,
  })
  const processing = snapshot()
  // Attachments are queued across tests, so let this one finish.
  await act(() => {
    images.forEach((image) => image.dispatchEvent(new Event('error')))
    return Promise.resolve()
  })
  await vi.waitFor(() => {
    expect(currentState?.isProcessingAttachments).toBe(false)
  })

  expect(processing).toEqual({
    disabled: [false, false, false, false, false, true],
    status: { role: 'status', text: 'Preparing attachments…' },
    startCalls: 0,
  })
})

it.each([{ setting: 'Engine' }, { setting: 'Model' }, { setting: 'Effort' }])(
  'Enter on the closed $setting select opens it without starting',
  async ({ setting }) => {
    await renderPanel({ initial: { selectedDirectory } })

    await act(async () => {
      requireElement(`[aria-label="${setting}"]`).focus()
      await userEvent.keyboard('{Enter}')
    })
    await vi.waitFor(() => {
      expect(listOptions().length).toBeGreaterThan(0)
    })

    expect(start.mock.calls).toEqual([])
  },
)

it('Tab moves from the message along the footer controls', async () => {
  await renderPanel({ initial: { selectedDirectory } })
  requireInput().focus()

  const sequence: (string | null)[] = []
  for (let count = 0; count < 6; count += 1) {
    await act(async () => {
      await userEvent.keyboard('{Tab}')
    })
    sequence.push(focusedName())
  }

  expect(sequence).toEqual([
    'Attach files',
    'Engine',
    'Model',
    'Effort',
    'Vibe mode',
    'Start session',
  ])
})

function keyHints() {
  return Array.from(
    container.querySelectorAll('.new-session-panel-key-hints span'),
    (hint) => hint.textContent,
  )
}

const chooseHints = ['↑↓ Move', '↵ Choose', 'Esc Close']

it.each([
  {
    name: 'while the directory is searched',
    initial: {},
    act: () => Promise.resolve(),
    hints: chooseHints,
  },
  {
    name: 'while skill suggestions are open',
    initial: { selectedDirectory },
    act: () => userEvent.type(requireInput(), '/de'),
    hints: chooseHints,
  },
  {
    name: 'while Start from is open',
    initial: { selectedDirectory },
    act: () =>
      userEvent.click(
        requireElement('[aria-label="Change what to start from"]'),
      ),
    hints: chooseHints,
  },
  {
    name: 'while a list is open',
    initial: { selectedDirectory },
    act: async () => {
      requireElement('[aria-label="Engine"]').focus()
      await userEvent.keyboard(' ')
      await highlight('Claude Code')
    },
    hints: chooseHints,
  },
  {
    name: 'on Retry',
    initial: { selectedDirectory },
    modelOptions: 'failed' as const,
    act: async () => {
      await openFailedModel()
      await userEvent.keyboard('{Tab}')
    },
    hints: ['Tab Retry', 'Esc Close'],
  },
  {
    name: 'while a launch is pending',
    initial: { selectedDirectory },
    launchPending: true,
    act: () => Promise.resolve(),
    hints: ['Esc Close'],
  },
  {
    name: 'after the focus leaves every control',
    initial: { selectedDirectory },
    act: () => {
      const startFrom = requireElement(
        '[aria-label="Change what to start from"]',
      )
      startFrom.focus()
      startFrom.blur()
      return Promise.resolve()
    },
    hints: ['Space Open', 'Tab Next field', 'Esc Close'],
  },
])('the key hints $name', async (testCase) => {
  await renderPanel(testCase)

  await act(async () => testCase.act())

  expect(keyHints()).toEqual(testCase.hints)
})

it.each([
  {
    target: 'textarea',
    hints: ['↵ Start', '⇧↵ / ⌥↵ New line', 'Tab Next field', 'Esc Close'],
  },
  { target: '[aria-label="Start session"]', hints: ['↵ Start', 'Esc Close'] },
  {
    target: '[aria-label="Change what to start from"]',
    hints: ['Space Open', 'Tab Next field', 'Esc Close'],
  },
  {
    target: '[aria-label="Engine"]',
    hints: ['Space Open', 'Tab Next field', 'Esc Close'],
  },
  {
    target: '[aria-label^="Change directory"]',
    hints: ['Space Open', 'Tab Next field', 'Esc Close'],
  },
  {
    target: '.new-session-restored-notice button',
    hints: ['Tab Next field', 'Esc Close'],
  },
])('the key hints follow the focus: $target', async ({ target, hints }) => {
  await renderPanel({
    initial: { selectedDirectory, initialMessage: 'task' },
  })

  act(() => {
    requireElement(target).focus()
  })

  expect(keyHints()).toEqual(hints)
})

it('opens Start from with Space and switches to list hints', async () => {
  await renderPanel({ initial: { selectedDirectory } })
  const field = requireElement('[aria-label="Change what to start from"]')
  act(() => {
    field.focus()
  })

  expect(keyHints()).toEqual(['Space Open', 'Tab Next field', 'Esc Close'])
  await userEvent.keyboard(' ')
  await vi.waitFor(() => {
    if (
      container.querySelector('[role="combobox"][aria-expanded="true"]') ===
      null
    )
      throw new Error('Space did not open Start from')
  })

  expect(keyHints()).toEqual(chooseHints)
})
