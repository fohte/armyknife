import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { RestartAllDialog } from '#components/restart-all-dialog'

let container: HTMLDivElement
let root: Root | null = null

function dialogText() {
  const dialog = document.querySelector('[role="alertdialog"]')
  if (dialog === null) throw new Error('Expected a rendered dialog')
  return Array.from(
    dialog.querySelectorAll('h2, p, th, td, button'),
    (element) => element.textContent.replace(/\s+/g, ' ').trim(),
  )
}

function dialogButton(label: string) {
  const button = Array.from(
    document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button'),
  ).find((candidate) => candidate.textContent.trim() === label)
  if (button === undefined) throw new Error(`Expected a "${label}" button`)
  return button
}

function engineSelectionState(select: HTMLSelectElement) {
  return {
    value: select.value,
    options: Array.from(select.options, ({ value, textContent }) => ({
      value,
      label: textContent,
    })),
  }
}

function restartControlState(
  confirmButton: HTMLButtonElement,
  engineSelect: HTMLSelectElement,
) {
  return {
    confirmDisabled: confirmButton.disabled,
    engineDisabled: engineSelect.disabled,
  }
}

function renderConfirmation(
  mode: 'immediate' | 'whenIdle',
  targets: readonly { sessionId: string }[],
  onCancel: () => void,
  onConfirm: () => void,
  onEngineChange: (engine: 'all' | 'claude' | 'codex') => void = () =>
    undefined,
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        state={{
          kind: 'confirm',
          mode,
          engine: 'all',
          preview: {
            targets: targets.map((target) => ({ ...target, engine: 'claude' })),
            stopped: [],
            excluded: [],
            unknown: [],
          },
        }}
        onCancel={onCancel}
        onConfirm={onConfirm}
        onEngineChange={onEngineChange}
        onUpdateToLatestModelChange={() => undefined}
      />,
    )
  })
}

function renderLatestModelChoice(
  {
    engine = 'all',
    live = true,
    stopped = 2,
    updateToLatestModel = true,
  }: {
    engine?: 'all' | 'claude' | 'codex'
    live?: boolean
    stopped?: number
    updateToLatestModel?: boolean
  },
  onUpdateToLatestModelChange: (value: boolean) => void = () => undefined,
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        state={{
          kind: 'confirm',
          mode: 'immediate',
          engine,
          updateToLatestModel,
          preview: {
            targets: live
              ? [
                  { sessionId: 'claude-session', engine: 'claude' },
                  { sessionId: 'codex-session', engine: 'codex' },
                ]
              : [],
            stopped: Array.from({ length: stopped }, (_, index) => ({
              sessionId: `paused-${String(index)}`,
            })),
            excluded: [],
            unknown: [],
          },
        }}
        onCancel={() => undefined}
        onConfirm={() => undefined}
        onEngineChange={() => undefined}
        onUpdateToLatestModelChange={onUpdateToLatestModelChange}
      />,
    )
  })
}

function latestModelState() {
  const checkbox = document.querySelector<HTMLInputElement>(
    '[role="alertdialog"] input[type="checkbox"]',
  )
  if (checkbox === null) throw new Error('Expected a checkbox')
  const confirm = document.querySelector<HTMLButtonElement>(
    '.confirm-dialog-confirm',
  )
  if (confirm === null) throw new Error('Expected a confirm button')
  return {
    checked: checkbox.checked,
    checkboxDisabled: checkbox.disabled,
    rows: Array.from(
      document.querySelectorAll('[role="alertdialog"] tr'),
      (row) => Array.from(row.children, (cell) => cell.textContent),
    ),
    confirm: confirm.textContent,
    confirmDisabled: confirm.disabled,
    danger: confirm.classList.contains('confirm-dialog-confirm--danger'),
  }
}

it.each([
  {
    name: 'the update is on',
    props: {},
    expected: {
      checked: true,
      checkboxDisabled: false,
      rows: [
        ['Running Claude Code', '1', 'Restart now on the latest model'],
        ['Running Codex', '1', 'Restart now on the same model'],
        [
          'Stopped Claude Code',
          '2',
          'Stay stopped. Latest model the next time they resume',
        ],
      ],
      confirm: 'Restart all now',
      confirmDisabled: false,
      danger: true,
    },
  },
  {
    name: 'the update is off',
    props: { updateToLatestModel: false, live: false },
    expected: {
      checked: false,
      checkboxDisabled: false,
      rows: [
        ['Running Claude Code', '0', 'Nothing to restart'],
        ['Running Codex', '0', 'Nothing to restart'],
        ['Stopped Claude Code', '2', 'No change'],
      ],
      confirm: 'Restart all now',
      confirmDisabled: true,
      danger: true,
    },
  },
  {
    name: 'only stopped sessions can change',
    props: { live: false },
    expected: {
      checked: true,
      checkboxDisabled: false,
      rows: [
        ['Running Claude Code', '0', 'Nothing to restart'],
        ['Running Codex', '0', 'Nothing to restart'],
        [
          'Stopped Claude Code',
          '2',
          'Stay stopped. Latest model the next time they resume',
        ],
      ],
      confirm: 'Update 2 stopped',
      confirmDisabled: false,
      danger: false,
    },
  },
  {
    name: 'nothing can change',
    props: { live: false, stopped: 0 },
    expected: {
      checked: true,
      checkboxDisabled: false,
      rows: [
        ['Running Claude Code', '0', 'Nothing to restart'],
        ['Running Codex', '0', 'Nothing to restart'],
        [
          'Stopped Claude Code',
          '0',
          'Stay stopped. Latest model the next time they resume',
        ],
      ],
      confirm: 'Restart all now',
      confirmDisabled: true,
      danger: true,
    },
  },
  {
    name: 'Codex is selected',
    props: { engine: 'codex' as const },
    expected: {
      checked: false,
      checkboxDisabled: true,
      rows: [['Running Codex', '1', 'Restart now on the same model']],
      confirm: 'Restart all now',
      confirmDisabled: false,
      danger: true,
    },
  },
])('shows what each session gets when $name', ({ props, expected }) => {
  renderLatestModelChoice(props)

  expect(latestModelState()).toEqual(expected)
})

it('reports a change of the latest model choice', () => {
  const onChange = vi.fn()
  renderLatestModelChoice({ updateToLatestModel: false }, onChange)

  act(() => {
    document
      .querySelector<HTMLInputElement>(
        '[role="alertdialog"] input[type="checkbox"]',
      )
      ?.click()
  })

  expect(onChange.mock.calls).toEqual([[true]])
})

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows which work an immediate restart interrupts', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation(
    'immediate',
    [{ sessionId: 'live-session' }],
    onCancel,
    onConfirm,
  )

  expect(dialogText()).toEqual([
    'Restart all live sessions now?',
    'Immediate restart stops each current turn, background task, and subagent before resuming the same conversation.',
    'Opus stays Opus, and Sonnet stays Sonnet.',
    'Running Claude Code',
    '1',
    'Restart now on the same model',
    'Running Codex',
    '0',
    'Nothing to restart',
    'Stopped Claude Code',
    '0',
    'No change',
    '0 excluded · 0 unknown',
    'Cancel',
    'Restart all now',
  ])
})

it('offers every engine filter with All engines selected', () => {
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    () => undefined,
    () => undefined,
  )
  const engineSelect = document.querySelector<HTMLSelectElement>(
    '[aria-label="Engine"]',
  )
  if (engineSelect === null) throw new Error('Expected an engine selector')

  expect(engineSelectionState(engineSelect)).toEqual({
    value: 'all',
    options: [
      { value: 'all', label: 'All engines' },
      { value: 'claude', label: 'Claude Code' },
      { value: 'codex', label: 'Codex' },
    ],
  })
})

it('keeps the confirmation open while the filtered preview refreshes', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        state={{
          kind: 'confirm',
          mode: 'whenIdle',
          engine: 'codex',
          preview: { targets: [], stopped: [], excluded: [], unknown: [] },
          previewLoading: true,
        }}
        onCancel={() => undefined}
        onConfirm={() => undefined}
        onEngineChange={() => undefined}
        onUpdateToLatestModelChange={() => undefined}
      />,
    )
  })

  const engineSelect = document.querySelector<HTMLSelectElement>(
    '[aria-label="Engine"]',
  )
  if (engineSelect === null) throw new Error('Expected an engine selector')
  expect(dialogText()).toEqual([
    'Restart all live sessions when idle?',
    'Each live session restarts after its current turn, background tasks, and subagents finish.',
    'Not available for Codex. Codex sessions keep their model.',
    'Checking session targets…',
    'Cancel',
    'Restart all when idle',
  ])
  expect(
    restartControlState(dialogButton('Restart all when idle'), engineSelect),
  ).toEqual({ confirmDisabled: true, engineDisabled: false })
})

it('disables immediate restart when no targets are available', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation('immediate', [], onCancel, onConfirm)
  expect(dialogButton('Restart all now').disabled).toBe(true)
})

it('reports the selected engine when the preview filter changes', () => {
  const onEngineChange = vi.fn()
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    () => undefined,
    () => undefined,
    onEngineChange,
  )
  const select = document.querySelector<HTMLSelectElement>(
    '[aria-label="Engine"]',
  )
  if (select === null) throw new Error('Expected an engine selector')
  act(() => {
    select.value = 'claude'
    select.dispatchEvent(new Event('change', { bubbles: true }))
  })

  expect(onEngineChange.mock.calls).toEqual([['claude']])
})

it('calls the cancel callback when cancel is clicked', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    onCancel,
    onConfirm,
  )
  act(() => {
    dialogButton('Cancel').click()
  })

  expect(onCancel.mock.calls.length).toBe(1)
})

it('calls the confirm callback when restart is confirmed', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    onCancel,
    onConfirm,
  )
  act(() => {
    dialogButton('Restart all when idle').click()
  })

  expect(onConfirm.mock.calls.length).toBe(1)
})
