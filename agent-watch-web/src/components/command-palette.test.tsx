import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import {
  getCommandPaletteModifierLabel,
  getCommandPaletteShortcut,
} from '#command-palette-shortcut'
import { CommandPalette } from '#components/command-palette'
import { itemIcon } from '#components/command-palette-item'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

function actionsResponse(restart: boolean) {
  return new Response(
    JSON.stringify({
      message: true,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: true,
      rewind: false,
      restart,
    }),
    { headers: { 'content-type': 'application/json' } },
  )
}

const session: Session = {
  id: 'session-alerts',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Review notification settings',
  preview: null,
  elapsedSeconds: 300,
  unread: true,
  task: {
    id: 'task-alerts',
    number: 42,
    title: 'Improve notifications',
    priority: 1,
  },
  repo: 'example/web-app',
  branch: 'feature/sample-change',
  canOpenInTerminal: true,
  project: 'notification refresh',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

function renderPalette(
  props: Partial<ComponentProps<typeof CommandPalette>> = {},
) {
  // A second call renders the same palette again with new props.
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <CommandPalette
        sessions={[session]}
        recentSessionIds={[]}
        onClose={() => undefined}
        onCloseSession={() => undefined}
        onRestartSession={() => undefined}
        onOpenSession={() => undefined}
        onOpenSessionBeside={() => undefined}
        onLater={() => undefined}
        onOpenInTerminal={() => undefined}
        onRunCommand={() => undefined}
        {...props}
      />,
    )
  })
}

async function pressKeys(...keys: string[]) {
  for (const key of keys) {
    await act(async () => {
      await userEvent.keyboard(key)
    })
  }
}

async function openActionsMenu() {
  await pressKeys('{ArrowRight}')
  await vi.waitFor(() => {
    if (container.querySelector('[role="menu"]') === null) {
      throw new Error('Actions menu was not rendered')
    }
  })
}

async function hoverAt(x: number, y: number) {
  const target = document.createElement('div')
  target.style.position = 'fixed'
  target.style.left = `${String(x)}px`
  target.style.top = `${String(y)}px`
  target.style.width = '2px'
  target.style.height = '2px'
  target.style.zIndex = '1000'
  document.body.append(target)
  try {
    await act(async () => {
      await userEvent.hover(target)
    })
  } finally {
    target.remove()
  }
}

const openBesideModifier = getCommandPaletteModifierLabel(
  getCommandPaletteShortcut(navigator.platform),
)

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => Promise.resolve(actionsResponse(false))),
  )
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it.each([
  ['macOS', 'MacIntel', { metaKey: true }],
  ['other platforms', 'Linux x86_64', { ctrlKey: true }],
] as const)(
  'opens the selected session beside with Enter on %s',
  (_name, platform, modifiers) => {
    vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform)
    const onOpenSession = vi.fn<(id: string) => void>()
    const onOpenSessionBeside = vi.fn<(id: string) => void>()
    renderPalette({ onOpenSession, onOpenSessionBeside })
    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
    )
    if (input === null) throw new Error('Palette input was not rendered')
    const event = new KeyboardEvent('keydown', {
      key: 'Enter',
      bubbles: true,
      cancelable: true,
      ...modifiers,
    })

    act(() => {
      input.dispatchEvent(event)
    })

    const getActual = () => ({
      defaultPrevented: event.defaultPrevented,
      besideCalls: onOpenSessionBeside.mock.calls,
      openCalls: onOpenSession.mock.calls,
    })
    expect(getActual()).toEqual({
      defaultPrevented: true,
      besideCalls: [['session-alerts']],
      openCalls: [],
    })
  },
)

it('shows the primary task and the count of other linked tasks for a session', () => {
  renderPalette({
    sessions: [
      {
        ...session,
        tasks: [
          {
            id: 'task-alerts',
            number: 42,
            title: 'Improve notifications',
            priority: 1,
          },
          {
            id: 'task-delivery',
            number: 43,
            title: 'Document delivery behavior',
            priority: null,
          },
        ],
      },
    ],
  })

  const snapshot = () => ({
    task: container.querySelector('.session-task')?.textContent,
    repo: container.querySelector('.session-repo-label')?.textContent,
  })
  expect(snapshot()).toEqual({
    task: 'P1 tq-42 Improve notifications +1',
    repo: 'example/web-app',
  })
})

it.each([
  [
    'needs action',
    'needs_action',
    'Question',
    300,
    'Question',
    '5m',
    true,
    false,
  ],
  [
    'needs action without a kind',
    'needs_action',
    null,
    300,
    'Stopped',
    '5m',
    true,
    false,
  ],
  ['error', 'needs_action', 'Error', 720, 'Error', '12m', true, false],
  ['in progress', 'in_progress', null, 30, 'Working', '30s', false, true],
  ['later', 'later', null, 90, 'Stopped', '1m', true, false],
  ['done', 'done', null, 360, 'Done', '6m', false, false],
  [
    'short session',
    'needs_action',
    'Question',
    8,
    'Question',
    '8s',
    true,
    false,
  ],
  [
    '59 seconds',
    'needs_action',
    'Question',
    59,
    'Question',
    '59s',
    true,
    false,
  ],
  ['60 seconds', 'needs_action', 'Question', 60, 'Question', '1m', true, false],
  [
    '59 minutes',
    'needs_action',
    'Question',
    3_540,
    'Question',
    '59m',
    true,
    false,
  ],
  [
    '60 minutes',
    'needs_action',
    'Question',
    3_600,
    'Question',
    '1h',
    true,
    false,
  ],
  [
    '90 minutes',
    'needs_action',
    'Question',
    5_400,
    'Question',
    '1h',
    true,
    false,
  ],
  [
    '24 hours',
    'needs_action',
    'Question',
    86_400,
    'Question',
    '1d',
    true,
    false,
  ],
  ['unknown category', 'blocked', null, 60, 'Stopped', '1m', true, false],
] as const)(
  'renders the %s status icon and elapsed time',
  (
    _name,
    category,
    kind,
    elapsedSeconds,
    expectedStatus,
    expectedAge,
    hasKindIcon,
    hasWorkingDot,
  ) => {
    renderPalette({
      sessions: [{ ...session, category, kind, elapsedSeconds }],
      initialQuery: 'Review notification settings',
    })

    const item = container.querySelector('.command-palette-item')
    const snapshot = () => ({
      status: item
        ?.querySelector('.session-row-status')
        ?.getAttribute('aria-label'),
      hasKindIcon: item?.querySelector('.session-row-kind-icon') !== null,
      hasWorkingDot: item?.querySelector('.session-row-status-mark') !== null,
      age: item?.querySelector('.session-age')?.textContent,
      title: item?.querySelector('.session-title')?.textContent,
    })
    expect(snapshot()).toEqual({
      status: expectedStatus,
      hasKindIcon,
      hasWorkingDot,
      age: expectedAge,
      title: 'Review notification settings',
    })
  },
)

it.each([
  ['needs action', 'needs_action', 'Question', 'needs-action'],
  ['in progress', 'in_progress', null, 'in-progress'],
  ['stopped in progress', 'in_progress', 'Stopped', 'in-progress'],
  ['Error overrides its category', 'in_progress', 'Error', 'error'],
] as const)(
  'uses the shared %s session tone in the command palette',
  (_label, category, kind, tone) => {
    renderPalette({
      sessions: [{ ...session, category, kind }],
      initialQuery: 'Review notification settings',
    })

    expect(
      container
        .querySelector('.command-palette-item')
        ?.getAttribute('data-tone'),
    ).toEqual(tone)
  },
)

it.each([
  ['task', '#notification', '#', 'tq-42 Improve notifications'],
  ['project', '@notification', '▤', 'notification refresh'],
  ['command', '>Close all done', '›', 'Close all done'],
] as const)(
  'renders a %s result with its marker and title',
  (_type, query, icon, title) => {
    renderPalette({ initialQuery: query })

    const item = container.querySelector('.command-palette-item')
    const actualIcon =
      item?.querySelector('.command-palette-status')?.textContent ?? ''
    const actualTitle =
      item?.querySelector('.command-palette-item-heading strong')
        ?.textContent ?? ''
    const actual = `${actualIcon}${actualTitle}`
    expect(actual).toEqual(`${icon}${title}`)
  },
)

it('uses a monochrome hourglass for Waiting sessions', () => {
  renderPalette({
    sessions: [{ ...session, category: 'waiting', kind: null }],
    initialQuery: 'Review notification settings',
  })

  const snapshot = () => ({
    paletteIcon: itemIcon({
      type: 'session',
      id: session.id,
      session: { ...session, category: 'waiting', kind: null },
    }),
    icon: container
      .querySelector(
        '.command-palette-item .session-row-status svg.lucide-hourglass',
      )
      ?.getAttribute('aria-hidden'),
  })

  expect(snapshot()).toEqual({ paletteIcon: '⌛︎', icon: 'true' })
})

it('names a task with its number in result rows and the actions menu', async () => {
  renderPalette({ initialQuery: '#notification' })

  expect(
    container.querySelector('.command-palette-item-heading strong')
      ?.textContent,
  ).toBe('tq-42 Improve notifications')

  await act(async () => {
    await userEvent.keyboard('{ArrowRight}')
  })

  const snapshot = () => ({
    actionHeading: container.querySelector('.command-palette-actions-target')
      ?.textContent,
    actionLabel: container
      .querySelector('[role="menu"]')
      ?.getAttribute('aria-label'),
  })
  expect(snapshot()).toEqual({
    actionHeading: 'tq-42 Improve notifications',
    actionLabel: 'tq-42 Improve notifications actions',
  })
})

it('shows task priority before the task result summary', () => {
  renderPalette({ initialQuery: '#notification' })

  expect(
    container.querySelector('.command-palette-item-subtitle')?.textContent,
  ).toBe('P1 · 1 session')
})

it('shows an em dash when a task has no priority', () => {
  renderPalette({
    initialQuery: '#57',
    sessions: [
      {
        ...session,
        task: {
          id: 'task-rollout',
          number: 57,
          title: 'Prepare a rollout plan',
          priority: null,
        },
      },
    ],
  })

  expect(
    container.querySelector('.command-palette-item-subtitle')?.textContent,
  ).toBe('P— · 1 session')
})

const newSession = {
  icon: '+',
  title: 'New session',
  subtitle: 'Start Claude Code or Codex in a directory',
}
const closeAllDone = {
  icon: '›',
  title: 'Close all done',
  subtitle: 'Close every done session',
}
const restartNow = {
  icon: '›',
  title: 'Restart all sessions now',
  subtitle: 'Restart every live session immediately',
}
const restartWhenIdle = {
  icon: '›',
  title: 'Restart all sessions when idle',
  subtitle: 'Restart every live session after it becomes idle',
}
const cancelRestarts = {
  icon: '›',
  title: 'Cancel all scheduled restarts',
  subtitle: 'Cancel every restart scheduled for when idle',
}
const listedCommands = [
  newSession,
  closeAllDone,
  restartNow,
  restartWhenIdle,
  cancelRestarts,
]

it.each([
  ['before anything is typed', '', listedCommands],
  // Only the title of Close all done has no word starting with "s".
  [
    'in a search',
    's',
    [newSession, restartNow, restartWhenIdle, cancelRestarts, closeAllDone],
  ],
  ['in the Commands scope', '>', listedCommands],
])(
  'shows the five designed commands with their descriptions %s',
  (_label, initialQuery, commands) => {
    renderPalette({ initialQuery })

    const getActual = () => ({
      commands: Array.from(
        container.querySelectorAll(
          '.command-palette-item[data-tone="command"]',
        ),
      ).map((item) => ({
        icon: item.querySelector('.command-palette-status')?.textContent,
        title: item.querySelector('.command-palette-item-heading strong')
          ?.textContent,
        subtitle: item.querySelector('.command-palette-item-subtitle')
          ?.textContent,
      })),
      scopes: Array.from(container.querySelectorAll('[role="tab"]')).map(
        (tab) => tab.textContent,
      ),
    })
    expect(getActual()).toEqual({
      commands,
      scopes: ['All', 'Sessions', 'tq tasks #', 'Projects @', 'Commands >'],
    })
  },
)

it('switches the scope with Tab and shows each scope prefix on its tab', async () => {
  renderPalette()

  await act(async () => {
    await userEvent.keyboard('{Tab}{Tab}')
  })

  expect(
    Array.from(container.querySelectorAll('[role="tab"]')).map((tab) => ({
      label: tab.textContent,
      selected: tab.getAttribute('aria-selected'),
    })),
  ).toEqual([
    { label: 'All', selected: 'false' },
    { label: 'Sessions', selected: 'false' },
    { label: 'tq tasks #', selected: 'true' },
    { label: 'Projects @', selected: 'false' },
    { label: 'Commands >', selected: 'false' },
  ])
})

it('picks a scope from a full-width prefix and drops it on a tab press', async () => {
  renderPalette()
  const state = () => ({
    selected: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    query: container.querySelector('input')?.value,
  })

  await pressKeys('＠', 'n')
  expect(state()).toEqual({ selected: 'Projects @', query: '＠n' })

  await pressKeys('{Tab}')
  expect(state()).toEqual({ selected: 'Commands >', query: 'n' })
})

it('shows nothing at the right end of a project row', () => {
  renderPalette({ initialQuery: '@notification' })

  expect(
    Array.from(
      container.querySelectorAll('.command-palette-item'),
      (item) => item.textContent,
    ),
  ).toEqual([
    '▤notification refresh1 sessions · 1 need action · example/web-app',
  ])
})

it.each([
  [
    'results',
    undefined,
    [
      '↵ Open',
      `${openBesideModifier}↵ Open beside`,
      '→ Actions',
      'Tab Scope',
      '# task · @ project · > command',
    ],
    'command-palette-hint-legend',
  ],
  [
    'actions',
    'session-alerts',
    ['↵ Run', '← Back', '# task · @ project · > command'],
    'command-palette-hint-legend',
  ],
] as const)(
  'renders %s footer hints with the right alignment only on the legend',
  (_name, initialActionItemId, expectedHints, expectedLegendClass) => {
    renderPalette(
      initialActionItemId === undefined ? {} : { initialActionItemId },
    )

    const snapshot = () => {
      const hints = container.querySelectorAll('.command-palette-hints > span')
      return {
        labels: Array.from(hints).map((hint) => hint.textContent),
        lastClassName: hints[hints.length - 1]?.className ?? '',
      }
    }
    expect(snapshot()).toEqual({
      labels: expectedHints,
      lastClassName: expectedLegendClass,
    })
  },
)

it('runs the selected command with Ctrl-n and Enter', async () => {
  const onRunCommand =
    vi.fn<NonNullable<ComponentProps<typeof CommandPalette>['onRunCommand']>>()
  renderPalette({ initialQuery: '>Restart all', onRunCommand })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')

  await act(async () => {
    await userEvent.keyboard('{Control>}n{/Control}')
    await userEvent.keyboard('{Enter}')
  })

  expect(onRunCommand.mock.calls).toEqual([
    [
      {
        type: 'command',
        id: 'restart-all-when-idle',
        label: 'Restart all sessions when idle',
        description: 'Restart every live session after it becomes idle',
      },
    ],
  ])
})

it('runs New session from the command palette', async () => {
  const onRunCommand =
    vi.fn<NonNullable<ComponentProps<typeof CommandPalette>['onRunCommand']>>()
  renderPalette({ initialQuery: '>New session', onRunCommand })

  await act(async () => {
    await userEvent.keyboard('{Enter}')
  })

  expect(onRunCommand.mock.calls).toEqual([
    [
      {
        type: 'command',
        id: 'new-session',
        label: 'New session',
        description: 'Start Claude Code or Codex in a directory',
      },
    ],
  ])
})

it('matches a session by branch name and renders the shared session row', () => {
  renderPalette({ initialQuery: 'feature/sample-change' })

  const snapshot = () => ({
    title: container.querySelector('.session-title')?.textContent,
    task: container.querySelector('.session-task')?.textContent,
    repo: container.querySelector('.session-repo-label')?.textContent,
    branch: container.querySelector('.session-branch')?.textContent,
  })
  expect(snapshot()).toEqual({
    title: 'Review notification settings',
    task: 'P1 tq-42 Improve notifications',
    repo: 'example/web-app',
    branch: 'feature/sample-change',
  })
})

it.each([
  ['omitted', undefined],
  ['null', null],
  ['blank', '   '],
] as const)(
  'keeps branch metadata out of the common row when it is %s',
  (_, branch) => {
    const sessionWithoutBranch: Session = { ...session }
    if (branch === undefined) {
      delete sessionWithoutBranch.branch
    } else {
      sessionWithoutBranch.branch = branch
    }
    renderPalette({ sessions: [sessionWithoutBranch] })

    const snapshot = () => ({
      task: container.querySelector('.session-task')?.textContent,
      repo: container.querySelector('.session-repo-label')?.textContent,
      branch: container.querySelector('.session-branch')?.textContent ?? null,
    })
    expect(snapshot()).toEqual({
      task: 'P1 tq-42 Improve notifications',
      repo: 'example/web-app',
      branch: null,
    })
  },
)

it('keeps the branch after the task when the repository is blank', () => {
  renderPalette({
    sessions: [
      {
        ...session,
        repo: '   ',
        branch: 'feature/sample-change',
      },
    ],
  })

  const snapshot = () => ({
    task: container.querySelector('.session-task')?.textContent,
    repo: container.querySelector('.session-repo-label')?.textContent,
    branch: container.querySelector('.session-branch')?.textContent,
  })
  expect(snapshot()).toEqual({
    task: 'P1 tq-42 Improve notifications',
    repo: '—',
    branch: 'feature/sample-change',
  })
})

it.each([
  ['caret before the query end', 2, 2, 3],
  ['a selection before the query end', 2, 6, 6],
] as const)(
  'keeps ArrowRight in the input for %s',
  async (_, start, end, expectedCaret) => {
    renderPalette({ initialQuery: 'notification' })
    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
    )
    if (input === null) throw new Error('Palette input was not rendered')
    input.setSelectionRange(start, end)

    await act(async () => {
      await userEvent.keyboard('{ArrowRight}')
    })

    const snapshot = () => ({
      actionMenu: container.querySelector('[role="menu"]') !== null,
      selectionEnd: input.selectionEnd,
      selectionStart: input.selectionStart,
    })

    expect(snapshot()).toEqual({
      actionMenu: false,
      selectionEnd: expectedCaret,
      selectionStart: expectedCaret,
    })
  },
)

it('opens the highlighted actions when the query caret is at the end', async () => {
  renderPalette({ initialQuery: 'Review' })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')
  input.setSelectionRange(input.value.length, input.value.length)

  await act(async () => {
    await userEvent.keyboard('{ArrowRight}')
  })

  expect(
    Array.from(container.querySelectorAll('[role="menuitem"]')).map(
      (item) => item.textContent,
    ),
  ).toEqual([
    'Open session↵',
    `Open beside${openBesideModifier}↵`,
    'Later',
    'Copy session ID',
    'Open in terminal',
    'Close this session',
  ])
})

it('opens the highlighted session actions with ArrowRight and runs Later', async () => {
  const onLater = vi.fn<(id: string) => void>()
  renderPalette({ onLater })

  await openActionsMenu()
  await pressKeys('{ArrowDown}', '{ArrowDown}', '{Enter}')

  expect(onLater.mock.calls).toEqual([['session-alerts']])
})

it('requests closing the highlighted session from its actions submenu', async () => {
  const onCloseSession = vi.fn<(id: string) => void>()
  renderPalette({ onCloseSession })

  await openActionsMenu()
  await pressKeys(
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{Enter}',
  )

  expect(onCloseSession.mock.calls).toEqual([['session-alerts']])
})

it.each([
  {
    state: 'needs an answer',
    category: 'needs_action' as const,
    subtitle: 'Review notification settings · Question · Asks before closing',
  },
  {
    state: 'is Done',
    category: 'done' as const,
    subtitle: 'Review notification settings · Done',
  },
])(
  'shows what closing does when the open session $state',
  ({ category, subtitle }) => {
    renderPalette({
      sessions: [{ ...session, category }],
      openSessionId: session.id,
      initialQuery: '>close',
    })

    expect(
      Array.from(container.querySelectorAll('.command-palette-item')).map(
        (row) => ({
          title: row.querySelector('strong')?.textContent,
          subtitle:
            row.querySelector('.command-palette-item-subtitle')?.textContent ??
            null,
        }),
      ),
    ).toEqual([
      { title: 'Close this session', subtitle },
      { title: 'Close all done', subtitle: 'Close every done session' },
    ])
  },
)

it('uses the server restart capability and confirms the restart with Enter', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(actionsResponse(true)),
  )
  vi.stubGlobal('fetch', fetchMock)
  const onClose = vi.fn()
  const onRestartSession =
    vi.fn<
      NonNullable<ComponentProps<typeof CommandPalette>['onRestartSession']>
    >()
  renderPalette({
    initialActionItemId: session.id,
    onClose,
    onRestartSession,
  })

  await vi.waitFor(() => {
    const restartAction = Array.from(
      container.querySelectorAll('[role="menuitem"]'),
    ).find((item) => item.textContent === 'Restart session')
    if (restartAction === undefined) {
      throw new Error('Restart action was not rendered from the capability')
    }
  })
  await pressKeys(
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{Enter}',
  )
  const confirmButton = document.body.querySelector<HTMLButtonElement>(
    '.confirm-dialog-confirm',
  )
  if (confirmButton === null) {
    throw new Error('Restart confirmation was not rendered')
  }
  expect(document.activeElement).toBe(confirmButton)
  await pressKeys('{Enter}')

  expect(onRestartSession.mock.calls).toEqual([
    [{ type: 'restart', sessionId: session.id }],
  ])
  expect(onClose.mock.calls).toEqual([[]])
})

it('requests a restart when idle without opening a confirmation', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => Promise.resolve(actionsResponse(true))),
  )
  const onRestartSession =
    vi.fn<
      NonNullable<ComponentProps<typeof CommandPalette>['onRestartSession']>
    >()
  renderPalette({ initialActionItemId: session.id, onRestartSession })
  await openActionsMenu()

  const restartWhenIdle = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
  ).find((item) => item.textContent === 'Restart when idle')
  if (restartWhenIdle === undefined) {
    throw new Error('Restart when idle action was not rendered')
  }
  await userEvent.click(restartWhenIdle)

  expect(onRestartSession.mock.calls).toEqual([
    [{ type: 'restart', sessionId: session.id, mode: 'whenIdle' }],
  ])
  expect(container.querySelector('.restart-session-confirmation')).toBeNull()
})

it('opens the highlighted session beside from the actions submenu', async () => {
  const onOpenSessionBeside = vi.fn<(id: string) => void>()
  renderPalette({ onOpenSessionBeside })

  await openActionsMenu()
  await pressKeys('{ArrowDown}', '{Enter}')

  expect(onOpenSessionBeside.mock.calls).toEqual([['session-alerts']])
})

it('opens the highlighted session in its terminal from the actions submenu', async () => {
  const onOpenInTerminal = vi.fn<(id: string) => void>()
  renderPalette({ onOpenInTerminal, initialActionItemId: session.id })
  const later = container.querySelectorAll('[role="menuitem"]')[2]
  if (later === undefined) throw new Error('Later action was not rendered')
  const { x, y, width, height } = later.getBoundingClientRect()

  await pressKeys('{ArrowLeft}')
  await hoverAt(x + width / 2, y + height / 2)
  await pressKeys('{ArrowRight}')
  await vi.waitFor(() => {
    if (container.querySelector('[role="menu"]') === null) {
      throw new Error('Actions menu was not rendered')
    }
  })
  await pressKeys(
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{ArrowDown}',
    '{Enter}',
  )

  const snapshot = () => ({
    calls: onOpenInTerminal.mock.calls,
    submenuVisible: container.querySelector('[role="menu"]') !== null,
  })
  expect(snapshot()).toEqual({
    calls: [['session-alerts']],
    submenuVisible: true,
  })
})

it('highlights an action when the pointer moves over it', async () => {
  renderPalette({ initialActionItemId: session.id })
  const later = container.querySelectorAll('[role="menuitem"]')[2]
  if (later === undefined) throw new Error('Later action was not rendered')

  await act(async () => {
    await userEvent.hover(later)
  })

  expect(
    Array.from(container.querySelectorAll('[role="menuitem"]')).map((item) =>
      item
        .closest('.command-palette-action')
        ?.getAttribute('data-palette-action-active'),
    ),
  ).toEqual(['false', 'false', 'true', 'false', 'false', 'false'])
})

it('keeps the keyboard-selected result when results change under a stationary pointer', async () => {
  const sessions = [
    {
      ...session,
      id: 'session-first',
      title: 'Review first notification',
      task: {
        id: 'task-first',
        number: 51,
        title: 'First notification task',
        priority: 1,
      },
    },
    {
      ...session,
      id: 'session-second',
      title: 'Review second notification',
      task: {
        id: 'task-second',
        number: 52,
        title: 'Second notification task',
        priority: 2,
      },
    },
    {
      ...session,
      id: 'session-third',
      title: 'Review third notification',
      task: {
        id: 'task-third',
        number: 53,
        title: 'Third notification task',
        priority: 3,
      },
    },
  ] satisfies Session[]
  renderPalette({ sessions, initialQuery: 'Review' })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')
  input.setSelectionRange(0, input.value.length)
  await act(async () => {
    await userEvent.keyboard('#')
  })
  const thirdTask = container.querySelectorAll('[role="option"]')[2]
  if (thirdTask === undefined) throw new Error('Third task was not rendered')
  const { x, y, width, height } = thirdTask.getBoundingClientRect()
  await act(async () => {
    await userEvent.fill(input, 'Review')
  })
  await hoverAt(x + width / 2, y + height / 2)

  input.setSelectionRange(0, input.value.length)
  await act(async () => {
    await userEvent.keyboard('#')
  })

  expect(
    Array.from(container.querySelectorAll('[role="option"]')).map((item) => ({
      title: item.querySelector('.command-palette-item-heading strong')
        ?.textContent,
      selected: item.getAttribute('aria-selected'),
    })),
  ).toEqual([
    { title: 'tq-51 First notification task', selected: 'true' },
    { title: 'tq-52 Second notification task', selected: 'false' },
    { title: 'tq-53 Third notification task', selected: 'false' },
  ])
})

it('highlights a result when the pointer moves over it', async () => {
  const sessions = [
    {
      ...session,
      id: 'session-first',
      title: 'Review first notification',
      task: {
        id: 'task-first',
        number: 51,
        title: 'First notification task',
        priority: 1,
      },
    },
    {
      ...session,
      id: 'session-second',
      title: 'Review second notification',
      task: {
        id: 'task-second',
        number: 52,
        title: 'Second notification task',
        priority: 2,
      },
    },
  ] satisfies Session[]
  renderPalette({ sessions, initialQuery: 'Review' })
  const secondResult = container.querySelectorAll('[role="option"]')[1]
  if (secondResult === undefined)
    throw new Error('Second result was not rendered')

  await act(async () => {
    await userEvent.hover(secondResult)
  })

  expect(
    Array.from(container.querySelectorAll('[role="option"]')).map((item) =>
      item.getAttribute('aria-selected'),
    ),
  ).toEqual(['false', 'true'])
})

it('shows terminal focus progress in the actions submenu', () => {
  renderPalette({
    initialActionItemId: session.id,
    pendingFocusSessionId: session.id,
  })
  const button = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
  ).find((item) => item.textContent === 'Opening terminal…')
  if (button === undefined) throw new Error('Expected terminal focus action')

  const snapshot = () => ({
    label: button.textContent,
    disabled: button.disabled,
    busy: button.getAttribute('aria-busy'),
    submenuVisible: container.querySelector('[role="menu"]') !== null,
  })
  expect(snapshot()).toEqual({
    label: 'Opening terminal…',
    disabled: true,
    busy: 'true',
    submenuVisible: true,
  })
})

it('copies the session ID from the actions submenu with Enter', async () => {
  const writeText = vi
    .fn<(text: string) => Promise<void>>()
    .mockResolvedValue(undefined)
  vi.stubGlobal('navigator', {
    clipboard: { writeText },
    platform: 'Linux x86_64',
  })
  renderPalette()

  await openActionsMenu()
  await pressKeys('{ArrowDown}', '{ArrowDown}', '{ArrowDown}', '{Enter}')

  const snapshot = () => ({
    clipboardCalls: writeText.mock.calls,
    activeActionLabel: container.querySelector(
      '[data-palette-action-active="true"] button',
    )?.textContent,
  })

  expect(snapshot()).toEqual({
    clipboardCalls: [['session-alerts']],
    activeActionLabel: 'Copied',
  })
})

it('hides terminal action when the session has no terminal capability', () => {
  const unavailableSession = { ...session, canOpenInTerminal: false }
  renderPalette({
    initialActionItemId: unavailableSession.id,
    sessions: [unavailableSession],
  })

  expect(
    Array.from(container.querySelectorAll('[role="menuitem"]')).map(
      (item) => item.textContent,
    ),
  ).toEqual([
    'Open session↵',
    `Open beside${openBesideModifier}↵`,
    'Later',
    'Copy session ID',
    'Close this session',
  ])
})

const sibling: Session = {
  ...session,
  id: 'session-retries',
  title: 'Retry failed notifications',
}

const unrelated: Session = {
  ...session,
  id: 'session-guide',
  title: 'Update the setup guide',
  task: {
    id: 'task-guide',
    number: 57,
    title: 'Write the notifications guide',
    priority: 2,
  },
  project: 'developer guides',
}

const pickSessions = [session, sibling, unrelated]

function paletteInput() {
  const input = container.querySelector<HTMLInputElement>(
    '.command-palette-search input',
  )
  if (input === null) throw new Error('Palette input was not rendered')
  return input
}

function paletteSnapshot() {
  const input = paletteInput()
  return {
    chip:
      container.querySelector('.command-palette-chip-label')?.textContent ??
      null,
    removeLabel:
      container
        .querySelector('.command-palette-chip button')
        ?.getAttribute('aria-label') ?? null,
    label: input.getAttribute('aria-label'),
    placeholder: input.placeholder,
    value: input.value,
    focused: document.activeElement === input,
    scope: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    headings: Array.from(
      container.querySelectorAll('.command-palette-group h2'),
      (heading) => heading.textContent,
    ),
    rows: Array.from(
      container.querySelectorAll('[role="option"]'),
      (row) =>
        `${row.getAttribute('aria-selected') === 'true' ? '> ' : ''}${
          row.querySelector('.session-title, strong')?.textContent ?? ''
        }`,
    ),
    hints: Array.from(
      container.querySelectorAll('.command-palette-hints > span'),
      (hint) => hint.textContent,
    ),
  }
}

const sessionHints = [
  '↵ Open',
  `${openBesideModifier}↵ Open beside`,
  '→ Actions',
]

const jumpLabel =
  'Jump to a session, tq task or project, or type > for commands'

const pickedTask = {
  chip: 'tq-42 Improve notifications',
  removeLabel: 'Remove tq-42',
  label: 'Search its sessions',
  placeholder: 'Search its sessions',
  value: '',
  focused: true,
  scope: 'Sessions',
  headings: ['SESSIONS'],
  rows: ['> Review notification settings', 'Retry failed notifications'],
  hints: [...sessionHints, '⌫ Back'],
}

const taskList = {
  chip: null,
  removeLabel: null,
  label: jumpLabel,
  placeholder: jumpLabel,
  value: '#notification',
  focused: true,
  scope: 'tq tasks #',
  headings: ['TQ TASKS'],
  rows: [
    '> tq-42 Improve notifications',
    'tq-57 Write the notifications guide',
  ],
  hints: [
    '↵ Show sessions',
    `${openBesideModifier}↵ Open in tq`,
    '→ Actions',
    'Tab Scope',
    '# task · @ project · > command',
  ],
}

async function typeQuery(query: string) {
  await act(async () => {
    await userEvent.type(paletteInput(), query)
  })
}

async function click(selector: string, text?: string) {
  const target = Array.from(container.querySelectorAll(selector)).find(
    (element) => text === undefined || element.textContent === text,
  )
  if (target === undefined) throw new Error(`Missing element: ${selector}`)
  await act(async () => {
    await userEvent.click(target)
  })
}

it.each([
  ['Enter', () => pressKeys('{Enter}')],
  ['a click on the row', () => click('[role="option"]')],
  [
    'Show sessions in the actions menu',
    async () => {
      await openActionsMenu()
      await pressKeys('{Enter}')
    },
  ],
])('lists the sessions of a task after %s', async (_name, pick) => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')

  await pick()

  expect(paletteSnapshot()).toEqual(pickedTask)
})

it.each([
  ['#notification', ['Show sessions↵', `Open in tq${openBesideModifier}↵`]],
  ['@notification', ['Show sessions↵']],
  ['>Close all done', ['Run command↵']],
])('offers the actions of a %s result', async (query, labels) => {
  renderPalette({ initialQuery: query })

  await openActionsMenu()

  expect(
    Array.from(
      container.querySelectorAll('[role="menuitem"]'),
      (item) => item.textContent,
    ),
  ).toEqual(labels)
})

it('lists the sessions of a project with its name in the chip', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('@notification')

  await pressKeys('{Enter}')

  expect(paletteSnapshot()).toEqual({
    ...pickedTask,
    chip: 'notification refresh',
    removeLabel: 'Remove notification refresh',
  })
})

it.each([
  ['retry', ['> Retry failed notifications'], [...sessionHints, '⌫ Back']],
  // A separator alone is an empty query.
  [
    '#',
    ['> Review notification settings', 'Retry failed notifications'],
    [...sessionHints, '⌫ Back'],
  ],
  ['@', [], ['⌫ Back']],
  ['>', [], ['⌫ Back']],
])(
  'searches the listed sessions for %s without changing the scope',
  async (query, rows, hints) => {
    renderPalette({ sessions: pickSessions })
    await typeQuery('#notification')
    await pressKeys('{Enter}')

    await typeQuery(query)

    expect(paletteSnapshot()).toEqual({
      ...pickedTask,
      value: query,
      headings: rows.length === 0 ? [] : ['SESSIONS'],
      rows,
      hints,
    })
  },
)

it.each([
  [
    'Backspace on an emptied input',
    () => pressKeys('a', '{Backspace}', '{Backspace}'),
  ],
  ['the × of the chip', () => click('.command-palette-chip button')],
])('restores the list it was picked from with %s', async (_name, goBack) => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{ArrowDown}', '{Enter}')

  await goBack()

  expect(paletteSnapshot()).toEqual({
    ...taskList,
    rows: [
      'tq-42 Improve notifications',
      '> tq-57 Write the notifications guide',
    ],
  })
})

it('ignores Tab and Shift+Tab while sessions are listed', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{Enter}')

  await pressKeys('{Tab}', '{Shift>}{Tab}{/Shift}')

  expect(paletteSnapshot()).toEqual(pickedTask)
})

it('keeps the chip when the Sessions tab is pressed', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{Enter}')

  await click('[role="tab"]', 'Sessions')

  expect(paletteSnapshot()).toEqual({ ...pickedTask, focused: false })
})

it('drops the chip and moves to the scope of another tab', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{Enter}')

  await click('[role="tab"]', 'tq tasks #')

  expect(paletteSnapshot()).toEqual({
    ...taskList,
    value: '',
    focused: false,
  })
})

it('closes on Escape while sessions are listed', async () => {
  const onClose = vi.fn()
  renderPalette({ sessions: pickSessions, onClose })
  await typeQuery('#notification')
  await pressKeys('{Enter}')

  await pressKeys('{Escape}')

  expect(onClose.mock.calls).toEqual([[]])
})

it('opens a listed session with Enter', async () => {
  const onOpenSession = vi.fn<(id: string) => void>()
  renderPalette({ sessions: pickSessions, onOpenSession })
  await typeQuery('#notification')

  await pressKeys('{Enter}', '{ArrowDown}', '{Enter}')

  expect(onOpenSession.mock.calls).toEqual([['session-retries']])
})

it.each([
  ['>Close all done', ['↵ Run', '→ Actions', 'Tab Scope']],
  ['nothing matches this', ['Tab Scope']],
])('shows the keys for the rows of %s', (query, keys) => {
  renderPalette({ initialQuery: query })

  expect(paletteSnapshot().hints).toEqual([
    ...keys,
    '# task · @ project · > command',
  ])
})

it('selects the picked row again after the list has changed', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{ArrowDown}', '{Enter}')
  const earlier: Session = {
    ...session,
    id: 'session-rollout',
    task: {
      id: 'task-rollout',
      number: 12,
      title: 'Plan the notification rollout',
      priority: 3,
    },
  }

  renderPalette({ sessions: [earlier, ...pickSessions] })
  await pressKeys('{Backspace}')

  expect(paletteSnapshot()).toEqual({
    ...taskList,
    rows: [
      'tq-12 Plan the notification rollout',
      'tq-42 Improve notifications',
      '> tq-57 Write the notifications guide',
    ],
  })
})

it('keeps the selected row when a live update moves commands above it', () => {
  renderPalette({
    sessions: [{ ...session, title: 'Close the blinds' }],
    initialQuery: 'close',
  })

  renderPalette({
    sessions: [{ ...session, title: 'Blinds closet' }],
    initialQuery: 'close',
  })

  const snapshot = () => {
    const { headings, rows } = paletteSnapshot()
    return { headings, rows }
  }
  expect(snapshot()).toEqual({
    headings: ['COMMANDS', 'SESSIONS'],
    rows: ['Close all done', '> Blinds closet'],
  })
})

it('selects a row other than a command when the selected one is gone', () => {
  const closet = { ...session, id: 'session-closet', title: 'Blinds closet' }
  renderPalette({
    sessions: [{ ...session, title: 'Close the blinds' }, closet],
    initialQuery: 'close',
  })

  renderPalette({ sessions: [closet], initialQuery: 'close' })

  const snapshot = () => {
    const { headings, rows } = paletteSnapshot()
    return { headings, rows }
  }
  expect(snapshot()).toEqual({
    headings: ['COMMANDS', 'SESSIONS'],
    rows: ['Close all done', '> Blinds closet'],
  })
})

it('keeps the chip on Backspace while the actions of a listed session are open', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{Enter}')
  await openActionsMenu()

  await pressKeys('{Backspace}')

  const snapshot = () => ({
    chip: container.querySelector('.command-palette-chip-label')?.textContent,
    menuOpen: container.querySelector('[role="menu"]') !== null,
  })
  expect(snapshot()).toEqual({
    chip: 'tq-42 Improve notifications',
    menuOpen: true,
  })
})

it('hides the prefixes in the actions menu of a listed session', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{Enter}')

  await openActionsMenu()

  expect(paletteSnapshot().hints).toEqual(['↵ Run', '← Back'])
})

it('keeps the chip on a Backspace that edits an IME composition', async () => {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{Enter}')

  act(() => {
    paletteInput().dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Backspace',
        isComposing: true,
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  expect(paletteSnapshot()).toEqual(pickedTask)
})

it.each([
  ['composing keys', { isComposing: true }],
  ['keys that confirm a composition', { keyCode: 229 }],
])('leaves the palette as it is on %s', (_name, ime) => {
  const onClose = vi.fn()
  const onOpenSession = vi.fn<(id: string) => void>()
  renderPalette({ sessions: pickSessions, onClose, onOpenSession })
  const before = paletteSnapshot()
  const events = [
    { key: 'Enter' },
    { key: 'ArrowDown' },
    { key: 'ArrowUp' },
    { key: 'ArrowRight' },
    { key: 'Tab' },
    { key: 'Tab', shiftKey: true },
    { key: 'Escape' },
  ].map(
    (init) =>
      new KeyboardEvent('keydown', {
        ...init,
        ...ime,
        bubbles: true,
        cancelable: true,
      }),
  )

  for (const event of events) {
    act(() => {
      paletteInput().dispatchEvent(event)
    })
  }

  const snapshot = () => ({
    palette: paletteSnapshot(),
    menuOpen: container.querySelector('[role="menu"]') !== null,
    closed: onClose.mock.calls,
    opened: onOpenSession.mock.calls,
    defaultPrevented: events.map((event) => event.defaultPrevented),
  })
  expect(snapshot()).toEqual({
    palette: before,
    menuOpen: false,
    closed: [],
    opened: [],
    defaultPrevented: [false, false, false, false, false, false, false],
  })
})

it.each([
  ['the × of the chip', () => click('.command-palette-chip button'), taskList],
  [
    'another scope tab',
    () => click('[role="tab"]', 'tq tasks #'),
    { ...taskList, value: '' },
  ],
])(
  'closes the actions menu when the chip is dropped with %s',
  async (_name, drop, expected) => {
    renderPalette({ sessions: pickSessions })
    await typeQuery('#notification')
    await pressKeys('{Enter}')
    await openActionsMenu()

    await drop()

    const snapshot = () => ({
      ...paletteSnapshot(),
      menuOpen: container.querySelector('[role="menu"]') !== null,
    })
    expect(snapshot()).toEqual({ ...expected, menuOpen: false })
  },
)

const modEnter =
  openBesideModifier === '⌘'
    ? '{Meta>}{Enter}{/Meta}'
    : '{Control>}{Enter}{/Control}'

it.each([
  ['the modifier and Enter on the row', () => pressKeys(modEnter)],
  [
    'the modifier and Enter in the actions menu',
    async () => {
      await openActionsMenu()
      await pressKeys(modEnter)
    },
  ],
  [
    'Open in tq in the actions menu',
    async () => {
      await openActionsMenu()
      await pressKeys('{ArrowDown}', '{Enter}')
    },
  ],
])('opens a task in tq and closes with %s', async (_name, openInTq) => {
  const open = vi.spyOn(window, 'open').mockReturnValue(null)
  const onClose = vi.fn()
  renderPalette({ initialQuery: '#notification', onClose })

  await openInTq()

  const snapshot = () => ({
    opened: open.mock.calls,
    closed: onClose.mock.calls,
  })
  expect(snapshot()).toEqual({
    opened: [
      [
        'https://tq.fohte.net/tasks/task-alerts',
        '_blank',
        'noopener,noreferrer',
      ],
    ],
    closed: [[]],
  })
})

function overlaySnapshot() {
  return {
    rows: Array.from(
      container.querySelectorAll('[role="option"]'),
      (row) =>
        `${row.getAttribute('aria-selected') === 'true' ? '> ' : ''}${
          row.querySelector('strong')?.textContent ?? ''
        }`,
    ),
    action:
      container.querySelector('[data-palette-action-active="true"] button')
        ?.textContent ?? null,
    value: paletteInput().value,
    inputFocused: document.activeElement === paletteInput(),
  }
}

const secondTask = {
  rows: [
    'tq-42 Improve notifications',
    '> tq-57 Write the notifications guide',
  ],
  value: '#notification',
}

async function openSecondTaskActions() {
  renderPalette({ sessions: pickSessions })
  await typeQuery('#notification')
  await pressKeys('{ArrowDown}')
  await openActionsMenu()
}

const showSessions = 'Show sessions↵'
const openInTqAction = `Open in tq${openBesideModifier}↵`

it.each([
  ['no key', [], showSessions],
  ['ArrowDown', ['{ArrowDown}'], openInTqAction],
  ['Ctrl-n', ['{Control>}n{/Control}'], openInTqAction],
  ['ArrowUp', ['{ArrowDown}', '{ArrowUp}'], showSessions],
  ['Ctrl-p', ['{ArrowDown}', '{Control>}p{/Control}'], showSessions],
  ['ArrowRight', ['{ArrowDown}', '{ArrowRight}'], openInTqAction],
])('moves only within the actions with %s', async (_name, keys, action) => {
  await openSecondTaskActions()

  await pressKeys(...keys)

  expect(overlaySnapshot()).toEqual({
    ...secondTask,
    action,
    inputFocused: false,
  })
})

it.each([
  ['ArrowLeft', () => pressKeys('{ArrowLeft}')],
  ['Escape', () => pressKeys('{Escape}')],
  ['a press on the input', () => click('.command-palette-search input')],
  ['a press on another row', () => click('[role="option"]')],
])(
  'closes only the actions menu and returns to the input with %s',
  async (_name, close) => {
    await openSecondTaskActions()

    await close()

    expect(overlaySnapshot()).toEqual({
      ...secondTask,
      action: null,
      inputFocused: true,
    })
  },
)

it('keeps the selected row while the pointer moves over the list', async () => {
  await openSecondTaskActions()
  const firstRow = container.querySelector('[role="option"]')
  if (firstRow === null) throw new Error('No rows were rendered')

  await act(async () => {
    await userEvent.hover(firstRow)
  })

  expect(overlaySnapshot()).toEqual({
    ...secondTask,
    action: showSessions,
    inputFocused: false,
  })
})

it('opens a session beside with the modifier and Enter from another action', async () => {
  const onOpenSessionBeside = vi.fn<(id: string) => void>()
  renderPalette({ onOpenSessionBeside })
  await openActionsMenu()

  await pressKeys('{ArrowDown}', '{ArrowDown}', modEnter)

  expect(onOpenSessionBeside.mock.calls).toEqual([['session-alerts']])
})

it('runs the selected action with the modifier and Enter when no action has that key', async () => {
  const onRunCommand =
    vi.fn<NonNullable<ComponentProps<typeof CommandPalette>['onRunCommand']>>()
  renderPalette({ initialQuery: '>Close all done', onRunCommand })
  await openActionsMenu()

  await pressKeys(modEnter)

  expect(onRunCommand.mock.calls).toEqual([
    [
      {
        type: 'command',
        id: 'close-done',
        label: 'Close all done',
        description: 'Close every done session',
        runsAtOnce: true,
      },
    ],
  ])
})

it('keeps the row of the actions menu selected when the list changes', async () => {
  await openSecondTaskActions()
  const earlier: Session = {
    ...session,
    id: 'session-rollout',
    task: {
      id: 'task-rollout',
      number: 12,
      title: 'Plan the notification rollout',
      priority: 3,
    },
  }

  renderPalette({ sessions: [earlier, ...pickSessions] })

  expect(overlaySnapshot()).toEqual({
    rows: [
      'tq-12 Plan the notification rollout',
      'tq-42 Improve notifications',
      '> tq-57 Write the notifications guide',
    ],
    action: showSessions,
    value: '#notification',
    inputFocused: false,
  })
})

it('scrolls the scope tabs through to the last one on a narrow phone', async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(320, 640)
  renderPalette({ mobile: true })
  const scopes = container.querySelector<HTMLElement>('.command-palette-scopes')
  if (scopes === null) throw new Error('Scope tabs were not rendered')

  scopes.scrollLeft = scopes.scrollWidth

  const snapshot = () => ({
    overflowX: getComputedStyle(scopes).overflowX,
    lastTabReached:
      (scopes.lastElementChild?.getBoundingClientRect().right ?? Infinity) <=
      scopes.getBoundingClientRect().right,
  })
  expect(snapshot()).toEqual({ overflowX: 'auto', lastTabReached: true })
})

it('highlights what a typed query matched, without its scope prefix', async () => {
  renderPalette()

  await typeQuery('>done')

  expect(
    Array.from(
      container.querySelectorAll('mark.search-match'),
      (mark) => mark.textContent,
    ),
  ).toEqual(['done', 'done'])
})

it('counts a cut group and names the word that no row has', () => {
  renderPalette({
    sessions: Array.from({ length: 51 }, (_, index) => ({
      ...session,
      id: `session-${String(index)}`,
    })),
    initialScope: 'sessions',
    initialQuery: 'notification giraffe',
  })

  expect(
    Array.from(
      container.querySelectorAll('[role="status"], h2'),
      (element) => element.textContent,
    ),
  ).toEqual(['No results with giraffe', 'SESSIONS 50 of 51'])
})

it('scrolls to the top for typed words and the first row, not for a live update', async () => {
  const sessions = Array.from({ length: 30 }, (_, index) => ({
    ...session,
    id: `session-${String(index)}`,
  }))
  renderPalette({
    sessions,
    initialScope: 'sessions',
    initialQuery: 'notification giraffe',
  })
  const list = container.querySelector<HTMLElement>('[role="listbox"]')
  if (list === null) throw new Error('The result list was not rendered')
  const scrollAway = () => {
    list.scrollTop = 200
  }

  const scrollPositions = async () => {
    scrollAway()
    renderPalette({ sessions: [...sessions] })
    const afterUpdate = list.scrollTop

    await typeQuery(' settings')
    const afterTyping = list.scrollTop

    await pressKeys('{ArrowDown}')
    scrollAway()
    await pressKeys('{ArrowUp}')
    const afterGoingBack = list.scrollTop

    return { afterUpdate, afterTyping, afterGoingBack }
  }

  expect(await scrollPositions()).toEqual({
    afterUpdate: 200,
    afterTyping: 0,
    afterGoingBack: 0,
  })
})
