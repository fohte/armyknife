import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type {
  CliproxyApiAccount,
  CliproxyApiUsage,
  EngineQuota,
} from '#agent-usage'
import { QuotaPanel } from '#components/quota-panel'

let container: HTMLDivElement
let root: Root | null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

function visibleQuotaState(element: HTMLElement) {
  const windows = element.querySelectorAll('.quota-window')
  const expiredWindow = windows.item(0)
  const currentWindow = windows.item(1)
  return [
    expiredWindow.querySelector('.quota-window-percentage')?.textContent ??
      null,
    expiredWindow
      .querySelector('[role="meter"]')
      ?.getAttribute('aria-valuetext') ?? null,
    expiredWindow.querySelector('.quota-window-reset')?.textContent ?? null,
    expiredWindow.querySelector('.quota-meter-fill') === null,
    expiredWindow.querySelector('.quota-meter-pace') === null,
    currentWindow.querySelector('.quota-window-percentage')?.textContent ??
      null,
    currentWindow
      .querySelector('[role="meter"]')
      ?.getAttribute('aria-valuetext') ?? null,
  ]
}

function windowRows(windows: Iterable<Element>) {
  return Array.from(windows).map((window) => [
    window.firstElementChild?.textContent ?? null,
    window.querySelector('.quota-window-percentage')?.textContent ?? null,
    window.querySelector('.quota-window-reset')?.textContent ?? null,
  ])
}

function proxyPanelState(element: HTMLElement) {
  const toggle = element.querySelector('.quota-proxy-toggle')
  const accounts = Array.from(
    element.querySelectorAll<HTMLElement>('.quota-proxy-account'),
  ).map((account) => [
    account.querySelector('.quota-proxy-account-name')?.textContent ?? null,
    account.querySelector('.quota-proxy-flag')?.textContent ?? null,
    windowRows(account.querySelectorAll('.quota-window')),
  ])
  return {
    directEngines: Array.from(
      element.querySelectorAll('.quota-engine-name'),
    ).map((name) => name.textContent),
    toggle: toggle?.textContent ?? null,
    expanded: toggle?.getAttribute('aria-expanded') ?? null,
    pool: windowRows(element.querySelectorAll('.quota-proxy > .quota-window')),
    accounts,
  }
}

function directQuotaPanelState(element: HTMLElement) {
  const directRows = Array.from(
    element.querySelectorAll<HTMLElement>('.quota-engine'),
  ).map((row) => [
    row.querySelector('.quota-engine-name')?.textContent ?? null,
    row.querySelector('.quota-window-percentage')?.textContent ?? null,
  ])
  const proxyError = element.querySelector('.quota-panel-error')?.textContent
  return { directRows, proxyError }
}

it('hides an expired window while preserving the current window', () => {
  const nowSeconds = 1_800_000_000
  const claudeQuota: EngineQuota = {
    engine: 'claude',
    rateLimits: {
      fiveHour: {
        usedPercentage: 99,
        resetsAt: nowSeconds - 1,
        windowSeconds: 18_000,
      },
      sevenDay: {
        usedPercentage: 52,
        resetsAt: nowSeconds + 36_000,
        windowSeconds: 604_800,
      },
    },
    observedAt: '2030-01-15T12:00:00Z',
  }

  act(() => {
    root?.render(
      <QuotaPanel
        nowSeconds={nowSeconds}
        quotas={{ claude: claudeQuota, codex: null }}
      />,
    )
  })

  expect(visibleQuotaState(container)).toEqual([
    '--',
    'Unavailable',
    '--',
    true,
    true,
    '52%',
    '7d: 52% used, projected 55% at window end, below quota pace, resets in 10h0m',
  ])
})

it('right-aligns the quota reset time', () => {
  const nowSeconds = 1_800_000_000
  const quota: EngineQuota = {
    engine: 'claude',
    rateLimits: {
      fiveHour: {
        usedPercentage: 41,
        resetsAt: nowSeconds + 7_800,
        windowSeconds: 18_000,
      },
      sevenDay: null,
    },
    observedAt: '2030-01-15T12:00:00Z',
  }
  act(() => {
    root?.render(
      <QuotaPanel
        nowSeconds={nowSeconds}
        quotas={{ claude: quota, codex: null }}
      />,
    )
  })

  const resetTime = container.querySelector<HTMLElement>('.quota-window-reset')
  if (resetTime === null) throw new Error('The quota reset time is missing')

  expect(getComputedStyle(resetTime).textAlign).toBe('right')
})

it('keeps direct Claude and Codex quotas visible when proxy refresh fails', () => {
  const nowSeconds = 1_800_000_000
  const quota: EngineQuota = {
    engine: 'claude',
    rateLimits: {
      fiveHour: {
        usedPercentage: 41,
        resetsAt: nowSeconds + 7_800,
        windowSeconds: 18_000,
      },
      sevenDay: null,
    },
    observedAt: '2030-01-15T12:00:00Z',
  }
  const codexQuota: EngineQuota = {
    engine: 'codex',
    rateLimits: {
      fiveHour: {
        usedPercentage: 12,
        resetsAt: nowSeconds + 3_600,
        windowSeconds: 18_000,
      },
      sevenDay: null,
    },
    observedAt: '2030-01-15T12:00:00Z',
  }
  act(() => {
    root?.render(
      <QuotaPanel
        cliProxyApi={{ accounts: [], error: 'CLIProxyAPI returned HTTP 401' }}
        nowSeconds={nowSeconds}
        quotas={{ claude: quota, codex: codexQuota }}
      />,
    )
  })

  expect(directQuotaPanelState(container)).toEqual({
    directRows: [
      ['claude', '41%'],
      ['codex', '12%'],
    ],
    proxyError: 'CLIProxyAPI refresh failed: CLIProxyAPI returned HTTP 401',
  })
})

const proxyNowSeconds = 1_800_000_000

function proxyAccount(
  id: string,
  quota: CliproxyApiAccount['quota'],
): CliproxyApiAccount {
  return {
    id,
    label: id,
    status: null,
    statusMessage: null,
    disabled: false,
    unavailable: false,
    nextRetryAfter: null,
    cooldowns: null,
    quota,
  }
}

const noQuotaWindow = { status: null, usedPercentage: null, resetsAt: null }

const proxyUsage: CliproxyApiUsage = {
  error: null,
  accounts: [
    proxyAccount('main@example.com', {
      observedAt: new Date(proxyNowSeconds * 1_000).toISOString(),
      fiveHour: noQuotaWindow,
      sevenDay: {
        status: 'allowed',
        usedPercentage: 62,
        resetsAt: proxyNowSeconds + 262_800,
      },
    }),
    proxyAccount('sub@example.com', {
      observedAt: new Date((proxyNowSeconds - 9 * 3_600) * 1_000).toISOString(),
      fiveHour: {
        status: 'allowed',
        usedPercentage: 40,
        resetsAt: proxyNowSeconds + 7_800,
      },
      sevenDay: {
        status: 'allowed',
        usedPercentage: 30,
        resetsAt: proxyNowSeconds + 439_200,
      },
    }),
  ],
}

function renderProxyPanel(cliProxyApi: CliproxyApiUsage) {
  act(() => {
    root?.render(
      <QuotaPanel
        cliProxyApi={cliProxyApi}
        nowSeconds={proxyNowSeconds}
        quotas={{
          claude: {
            engine: 'claude',
            rateLimits: {
              fiveHour: {
                usedPercentage: 41,
                resetsAt: proxyNowSeconds + 7_800,
                windowSeconds: 18_000,
              },
              sevenDay: null,
            },
            observedAt: '2030-01-15T12:00:00Z',
          },
          codex: null,
        }}
      />,
    )
  })
}

it('replaces the direct claude row with the pooled proxy accounts, collapsed by default', () => {
  renderProxyPanel(proxyUsage)

  expect(proxyPanelState(container)).toEqual({
    directEngines: ['codex'],
    toggle: 'claude2 accounts',
    expanded: 'false',
    pool: [
      ['5h', '40%', '2h10m'],
      ['7d', '46%', '3d1h'],
    ],
    accounts: [],
  })
})

it('lists each account with its own windows when the claude heading is pressed', () => {
  renderProxyPanel(proxyUsage)
  const toggle = container.querySelector<HTMLButtonElement>(
    '.quota-proxy-toggle',
  )
  act(() => {
    toggle?.click()
  })

  expect(proxyPanelState(container)).toEqual({
    directEngines: ['codex'],
    toggle: 'claude2 accounts',
    expanded: 'true',
    pool: [
      ['5h', '40%', '2h10m'],
      ['7d', '46%', '3d1h'],
    ],
    accounts: [
      ['main@example.com', '5h unknown', [['7d', '62%', '3d1h']]],
      [
        'sub@example.com',
        '9h ago',
        [
          ['5h', '40%', '2h10m'],
          ['7d', '30%', '5d2h'],
        ],
      ],
    ],
  })
})

it('shows no 5h rows or flags when the accounts have no 5h window', () => {
  renderProxyPanel({
    error: null,
    accounts: [
      proxyAccount('main@example.com', {
        observedAt: null,
        fiveHour: null,
        sevenDay: {
          status: 'rejected',
          usedPercentage: 100,
          resetsAt: proxyNowSeconds + 262_800,
        },
      }),
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.quota-proxy-toggle')?.click()
  })

  expect(proxyPanelState(container)).toEqual({
    directEngines: ['codex'],
    toggle: 'claude1 account',
    expanded: 'true',
    pool: [['7d', '100%', '3d1h']],
    accounts: [['main@example.com', '', [['7d', '100%', '3d1h']]]],
  })
})

it('shows placeholders in the pooled rows when no account has a value', () => {
  renderProxyPanel({
    error: null,
    accounts: [
      proxyAccount('main@example.com', {
        observedAt: null,
        fiveHour: {
          status: null,
          usedPercentage: null,
          resetsAt: proxyNowSeconds + 3_600,
        },
        sevenDay: noQuotaWindow,
      }),
    ],
  })

  expect(proxyPanelState(container)).toEqual({
    directEngines: ['codex'],
    toggle: 'claude1 account· 1 issue',
    expanded: 'false',
    pool: [
      ['5h', '--', '--'],
      ['7d', '--', '--'],
    ],
    accounts: [],
  })
})

it('flags issues, counts failing accounts as used up in 7d, and leaves no-data accounts out', () => {
  const problem = (
    id: string,
    overrides: Partial<CliproxyApiAccount>,
  ): CliproxyApiAccount => ({
    ...proxyAccount(id, {
      observedAt: null,
      fiveHour: noQuotaWindow,
      sevenDay: noQuotaWindow,
    }),
    ...overrides,
  })
  renderProxyPanel({
    error: null,
    accounts: [
      ...proxyUsage.accounts,
      problem('team@example.com', { status: 'error' }),
      problem('spare@example.com', {
        unavailable: true,
        nextRetryAfter: new Date((proxyNowSeconds + 840) * 1_000).toISOString(),
      }),
      problem('old@example.com', { disabled: true }),
      problem('new@example.com', {}),
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.quota-proxy-toggle')?.click()
  })
  const state = proxyPanelState(container)

  expect(state).toEqual({
    directEngines: ['codex'],
    toggle: 'claude6 accounts· 4 issues',
    expanded: 'true',
    pool: [
      ['5h', '40%', '2h10m'],
      ['7d', '78%', '3d1h'],
    ],
    accounts: [
      ['main@example.com', '5h unknown', [['7d', '62%', '3d1h']]],
      [
        'sub@example.com',
        '9h ago',
        [
          ['5h', '40%', '2h10m'],
          ['7d', '30%', '5d2h'],
        ],
      ],
      ['team@example.com', 'auth error', []],
      ['spare@example.com', 'unavailable · retry 14m', []],
      ['old@example.com', 'disabled', []],
      ['new@example.com', 'no data yet', []],
    ],
  })
})
