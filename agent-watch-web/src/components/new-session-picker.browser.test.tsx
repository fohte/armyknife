import '#index.css'

import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { AsyncActionFeedbackHost } from '#components/async-action-feedback-host'
import { NewSessionForm } from '#components/new-session-form'
import { NewSessionPicker } from '#components/new-session-picker'
import type { LaunchSessionRequest } from '#new-session-api'
import {
  emptyNewSessionDraftFields,
  encodeNewSessionDraft,
  NEW_SESSION_DRAFT_STORAGE_KEY,
} from '#new-session-draft'
import type {
  StartFromBranch,
  StartFromPullRequest,
} from '#new-session-start-from-model'
import {
  exampleModelOptions,
  exampleSessionDirectories,
} from '#new-session-story-fixtures.test'
import { type NewSessionState, useNewSession } from '#use-new-session'

let container: HTMLDivElement
let root: Root | null = null
let currentState: NewSessionState | null = null

const noop = () => undefined

let start = vi.fn<(request: LaunchSessionRequest) => void>()
let modelOptionsFail = false

function Harness({
  isMobile,
  activityOpen,
  launchPending,
}: {
  isMobile: boolean
  activityOpen: boolean
  launchPending: boolean
}) {
  const state = useNewSession(true)
  currentState = state
  const [mode, setMode] = useState<'closed' | 'palette' | 'form'>('closed')

  return (
    <>
      <button
        onClick={() => {
          setMode('palette')
        }}
        type="button"
      >
        Opener
      </button>
      {mode === 'form' ? (
        <NewSessionForm
          state={state}
          onClose={() => undefined}
          onStart={() => undefined}
        />
      ) : null}
      {mode === 'palette' ? (
        <NewSessionPicker
          isMobile={isMobile}
          launchPending={launchPending}
          state={state}
          onClose={() => {
            setMode('closed')
          }}
          onOpenForm={() => {
            setMode('form')
          }}
          onStart={start}
        />
      ) : null}
      {mode === 'palette' && activityOpen ? (
        <AsyncActionFeedbackHost
          actions={[]}
          activityOpen
          cancel={noop}
          clearFinished={noop}
          closeActivity={noop}
          closeWithWorktree={noop}
          dismissToast={noop}
          openActivity={noop}
          openInTerminal={noop}
          retry={noop}
          selectedActionId={null}
          showCommandOutput={noop}
          toastBottomOffset={null}
          toastIds={[]}
        />
      ) : null}
      <button type="button">Behind</button>
    </>
  )
}

function requireElement(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null)
    throw new Error(`Expected element not found: ${selector}`)
  return element
}

function focused() {
  const element = document.activeElement
  return element?.getAttribute('aria-label') ?? element?.textContent
}

async function openPicker({
  isMobile = false,
  activityOpen = false,
  launchPending = false,
} = {}) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <Harness
        isMobile={isMobile}
        activityOpen={activityOpen}
        launchPending={launchPending}
      />,
    )
  })
  await act(async () => {
    await userEvent.click(requireElement('button'))
  })
  await vi.waitFor(() => {
    expect(currentState?.isLoadingDirectories).toBe(false)
    const codex = currentState?.engineOptions.codex
    if (modelOptionsFail) expect(codex?.error).not.toBeNull()
    else expect(codex?.modelOptions).not.toBeNull()
  })
}

async function focusAfter(...keys: string[]) {
  const sequence = [focused()]
  for (const key of keys) {
    await act(async () => {
      await userEvent.keyboard(key)
    })
    sequence.push(focused())
  }
  return sequence
}

// Enough to make the list scroll, which Chrome can turn into a tab stop.
const manyDirectories = [
  ...exampleSessionDirectories,
  ...Array.from({ length: 30 }, (_, index) => ({
    path: `/Users/example/work/project-${String(index)}`,
  })),
  // All recent, as an empty search lists only those.
].map((directory) => ({ ...directory, source: 'recent' as const }))
const pickerBranches: StartFromBranch[] = [
  {
    name: 'feature/sample-payload',
    lastCommittedAt: '2026-05-06T11:00:00Z',
    hasWorktree: true,
    sessionIds: [],
  },
]
const pickerPullRequests: StartFromPullRequest[] = [
  {
    number: 23,
    title: 'Review a sample payload',
    url: 'https://github.com/example/repository/pull/23',
    branch: 'feature/sample-payload',
    isDraft: false,
    updatedAt: '2026-05-06T11:30:00Z',
  },
]

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  start = vi.fn<(request: LaunchSessionRequest) => void>()
  modelOptionsFail = false
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  container = document.createElement('div')
  document.body.append(container)
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) => {
      const url = input instanceof Request ? input.url : input.toString()
      const body = url.includes('/api/directories')
        ? { directories: manyDirectories }
        : url.includes('/api/model-options')
          ? exampleModelOptions
          : url.includes('/api/branches')
            ? { branches: pickerBranches }
            : url.includes('/api/pull-requests')
              ? { pullRequests: pickerPullRequests }
              : { skills: [] }
      return Promise.resolve(
        modelOptionsFail && url.includes('/api/model-options')
          ? Response.json({ error: 'Fixture failure' }, { status: 503 })
          : Response.json(body),
      )
    }),
  )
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

const tab = '{Tab}'
const shiftTab = '{Shift>}{Tab}{/Shift}'

it('keeps Tab and Shift+Tab inside the dialog while searching directories', async () => {
  await openPicker()

  expect(await focusAfter(shiftTab, tab, shiftTab, shiftTab)).toEqual([
    'Directory',
    'Directory',
    'Directory',
    'Directory',
    'Directory',
  ])
})

function storeChosenDirectory() {
  window.localStorage.setItem(
    NEW_SESSION_DRAFT_STORAGE_KEY,
    encodeNewSessionDraft(
      {
        ...emptyNewSessionDraftFields(),
        directory: exampleSessionDirectories[0] ?? null,
      },
      '2026-05-06T12:03:00.000Z',
    ),
  )
}

it('shows a scrolled directory list from its top after typing', async () => {
  await openPicker()
  const list = requireElement('[aria-label="Directories"]')
  list.scrollTop = list.scrollHeight
  const scrolled = list.scrollTop > 0

  await act(async () => {
    await userEvent.type(requireElement('input[role="combobox"]'), 'project')
  })

  const snapshot = () => ({ scrolled, scrollTop: list.scrollTop })
  expect(snapshot()).toEqual({ scrolled: true, scrollTop: 0 })
})

it('starts from a pull request through the command palette', async () => {
  storeChosenDirectory()
  await openPicker()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  const pullRequestOption = await vi.waitFor(() => {
    const option = Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.new-session-start-from-option',
      ),
    ).find(({ textContent }) => textContent.includes('Review a sample payload'))
    if (option === undefined)
      throw new Error('The pull request option is missing')
    return option
  })
  await userEvent.click(pullRequestOption)
  await userEvent.click(requireElement('[aria-label="Start session"]'))

  await vi.waitFor(() => {
    expect(start.mock.calls).toEqual([
      [
        {
          directory: exampleSessionDirectories[0]?.path ?? '',
          engine: 'claude',
          worktree: true,
          branch: 'feature/sample-payload',
          initialMessage: '',
        },
      ],
    ])
  })
})

function dispatchDrag(selector: string, type: string) {
  const dataTransfer = new DataTransfer()
  dataTransfer.items.add(
    new File(['fixture image bytes'], 'diagram.png', { type: 'image/png' }),
  )
  act(() => {
    requireElement(selector).dispatchEvent(
      new DragEvent(type, {
        bubbles: true,
        cancelable: true,
        dataTransfer,
      }),
    )
  })
}

const attached = {
  indicator: 'Drop images to attach to the first message',
  attachments: ['diagram.png'],
}
const ignored = { indicator: null, attachments: [] }

it.each([
  {
    name: 'an image dropped while searching goes into the first message',
    target: 'input[role="combobox"]',
    expected: attached,
  },
  {
    name: 'an image dropped beside the form goes into the first message',
    chosen: true,
    target: '.new-session-picker-overlay',
    expected: attached,
  },
  {
    name: 'an image dropped on iPhone is ignored',
    isMobile: true,
    target: '.new-session-picker-overlay',
    expected: ignored,
  },
  {
    name: 'an image dropped while a session starts is ignored',
    launchPending: true,
    target: '.new-session-picker-overlay',
    expected: ignored,
  },
])('$name', async ({ chosen, isMobile, launchPending, target, expected }) => {
  if (chosen === true) storeChosenDirectory()
  await openPicker({
    isMobile: isMobile === true,
    launchPending: launchPending === true,
  })

  dispatchDrag(target, 'dragenter')
  const indicator =
    container.querySelector('.new-session-drop-target')?.textContent ?? null
  dispatchDrag(target, 'drop')
  await vi.waitFor(() => {
    expect(currentState?.isProcessingAttachments).toBe(false)
  })

  const outcome = () => ({
    indicator,
    attachments: currentState?.attachments.map(({ name }) => name),
  })
  expect(outcome()).toEqual(expected)
})

it('keeps Tab and Shift+Tab inside the dialog while writing', async () => {
  storeChosenDirectory()
  await openPicker()
  const field = 'Change directory, currently /Users/example/work/service'

  expect(await focusAfter(shiftTab, shiftTab, shiftTab, tab)).toEqual([
    'First message',
    'Change what to start from',
    field,
    'Clear',
    field,
  ])
})

it('keeps Tab inside the dialog after a setting had focus', async () => {
  storeChosenDirectory()
  await openPicker()
  await act(async () => {
    requireElement('[aria-label="Engine"]').focus()
    // The closed list is mounted a tick after its button takes focus.
    await new Promise((resolve) => setTimeout(resolve, 50))
    requireElement('.new-session-restored-notice button').focus()
  })

  const field = 'Change directory, currently /Users/example/work/service'
  expect(await focusAfter(tab)).toEqual(['Clear', field])
})

// A closed list stays in the DOM, hidden.
const listOptions = () =>
  Array.from(
    document.querySelectorAll<HTMLElement>(
      '[data-slot="select-content"] [role="option"]',
    ),
  ).filter((option) => option.checkVisibility())

async function openModelList() {
  await act(async () => {
    await userEvent.click(requireElement('[aria-label="Model"]'))
  })
  return vi.waitFor(() => {
    const option = listOptions()[0]
    if (option === undefined) throw new Error('The Model list is not open')
    return option
  })
}

// The test viewport is as narrow as a phone's, where the dialog fills it.
async function useDesktopViewport() {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(1280, 800)
}

// Returns whether the pressed corner of the screen is outside the dialog.
async function pressScreenCorner() {
  const dialog = requireElement('[role="dialog"]').getBoundingClientRect()
  const target = document.elementFromPoint(5, 5)
  if (target === null) throw new Error('Nothing is at the corner')
  await act(async () => {
    await userEvent.click(target, { position: { x: 5, y: 5 } })
  })
  return dialog.left > 5 && dialog.top > 5
}

it('shows the Model list above the dialog and closes only the list on an outside press', async () => {
  await useDesktopViewport()
  storeChosenDirectory()
  await openPicker()
  const option = await openModelList()

  const box = option.getBoundingClientRect()
  const onTop = option.contains(
    document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2),
  )
  const pressedOutside = await pressScreenCorner()

  const outcome = () => ({
    onTop,
    pressedOutside,
    options: listOptions(),
    dialog: container.querySelector('[role="dialog"]') !== null,
  })
  await vi.waitFor(() => {
    expect(outcome()).toEqual({
      onTop: true,
      pressedOutside: true,
      options: [],
      dialog: true,
    })
  })
})

it.each([{ setting: 'Engine' }, { setting: 'Model' }, { setting: 'Effort' }])(
  'Tab on the open $setting list stays in the dialog and starts nothing',
  async ({ setting }) => {
    storeChosenDirectory()
    await openPicker()
    await act(async () => {
      await userEvent.click(requireElement(`[aria-label="${setting}"]`))
    })
    await vi.waitFor(() => {
      expect(listOptions().length).toBeGreaterThan(0)
    })

    await act(async () => {
      await userEvent.keyboard('{Tab}')
      // Let the list move the focus.
      await new Promise((resolve) => setTimeout(resolve, 50))
    })

    const outcome = () => ({
      // The list is portaled out of the dialog, and counts as part of it.
      inDialog:
        document.activeElement?.closest(
          '[role="dialog"], .new-session-popup',
        ) != null,
      startCalls: start.mock.calls,
    })
    expect(outcome()).toEqual({ inDialog: true, startCalls: [] })
  },
)

const failedReason = () => document.querySelector('.new-session-model-failed p')

async function openFailedModel() {
  await act(async () => {
    requireElement('[aria-label="Model"]').focus()
    await userEvent.keyboard('{Enter}')
  })
  return vi.waitFor(() => {
    const reason = failedReason()
    if (reason === null) throw new Error('The failure reason is not shown')
    return reason
  })
}

async function reasonAndDialogClosedState() {
  await vi.waitFor(() => {
    expect(failedReason()).toBeNull()
  })
  return { dialog: container.querySelector('[role="dialog"]') !== null }
}

it('shows the model failure above the dialog and closes only it', async () => {
  modelOptionsFail = true
  await useDesktopViewport()
  storeChosenDirectory()
  await openPicker()

  const reason = await openFailedModel()
  const box = reason.getBoundingClientRect()
  const onTop = reason.contains(
    document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2),
  )
  const pressedOutside = await pressScreenCorner()
  const afterPress = await reasonAndDialogClosedState()
  await openFailedModel()
  await act(async () => {
    await userEvent.keyboard('{Escape}')
  })
  const afterEscape = await reasonAndDialogClosedState()

  const outcome = () => ({ onTop, pressedOutside, afterPress, afterEscape })
  expect(outcome()).toEqual({
    onTop: true,
    pressedOutside: true,
    afterPress: { dialog: true },
    afterEscape: { dialog: true },
  })
})

const clickDirectory = () =>
  userEvent.click(
    requireElement(
      '[aria-label="Select directory /Users/example/work/service"]',
    ),
  )

it.each([
  {
    name: 'Enter on PC stays in the dialog',
    isMobile: false,
    choose: () => userEvent.keyboard('{Enter}'),
    dialog: true,
  },
  {
    name: 'a click on PC stays in the dialog',
    isMobile: false,
    choose: clickDirectory,
    dialog: true,
  },
  {
    name: 'a tap on iPhone moves to the + screen',
    isMobile: true,
    choose: clickDirectory,
    dialog: false,
  },
])(
  'leaves focus on the form message after choosing a directory: $name',
  async ({ isMobile, choose, dialog }) => {
    await openPicker({ isMobile })
    await act(async () => {
      await choose()
    })

    const outcome = () => ({
      dialog: container.querySelector('[role="dialog"]') !== null,
      focused: focused(),
    })
    expect(outcome()).toEqual({ dialog, focused: 'First message' })
  },
)

it('does not focus the input when it opens on mobile', async () => {
  await openPicker({ isMobile: true })

  expect(focused()).toBe('Opener')
})

it('leaves focus to the Activity dialog opened over it', async () => {
  await openPicker({ activityOpen: true })

  act(() => {
    requireElement('.async-action-activity-close').focus()
  })

  expect(focused()).toBe('Close')
})
