import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { CliproxyApiUsage, EngineQuota } from '#agent-usage'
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

function proxyAccountPanelState(element: HTMLElement) {
  const accounts = Array.from(
    element.querySelectorAll<HTMLElement>('.quota-proxy-account'),
  ).map((account) => [
    account.querySelector('.quota-engine-name')?.textContent ?? null,
    account.querySelector('.quota-proxy-state')?.textContent ?? null,
    Array.from(account.querySelectorAll('.quota-window')).map((window) => [
      window.querySelector('.quota-window-percentage')?.textContent ?? null,
      window.querySelector('.quota-window-reset')?.textContent ?? null,
    ]),
    account.querySelector('.quota-proxy-observed')?.textContent ?? null,
  ])
  const remaining = element.querySelector('.quota-proxy-total')?.textContent
  return { accounts, remaining }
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

function incompleteProxyPanelState(element: HTMLElement) {
  const total = element.querySelector('.quota-proxy-total')?.textContent
  const account = element.querySelector<HTMLElement>('.quota-proxy-account')
  const quota = Array.from(
    account?.querySelectorAll('.quota-window') ?? [],
  ).map((window) => [
    window.querySelector('.quota-window-percentage')?.textContent ?? null,
    window.querySelector('.quota-window-reset')?.textContent ?? null,
  ])
  const observed = element.querySelector('.quota-proxy-observed')?.textContent
  return { total, quota, observed }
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

it('shows weekly-only proxy quota and account retry times', () => {
  const nowSeconds = 1_800_000_000
  const proxyUsage: CliproxyApiUsage = {
    error: null,
    accounts: [
      {
        id: 'fixture-account-cedar',
        label: 'Cedar',
        status: 'active',
        statusMessage: 'ready',
        disabled: false,
        unavailable: false,
        nextRetryAfter: null,
        cooldowns: [],
        quota: {
          observedAt: new Date((nowSeconds - 7_200) * 1_000).toISOString(),
          fiveHour: {
            status: 'allowed',
            usedPercentage: 42,
            resetsAt: nowSeconds + 3_600,
          },
          sevenDay: {
            status: 'allowed',
            usedPercentage: 68,
            resetsAt: nowSeconds + 86_400,
          },
        },
      },
      {
        id: 'fixture-account-maple',
        label: 'Maple',
        status: 'error',
        statusMessage: 'weekly quota exhausted',
        disabled: false,
        unavailable: true,
        nextRetryAfter: '2027-01-15T09:00:00.123456789Z',
        cooldowns: [
          {
            reason: 'weekly quota',
            retry_at: '2027-01-15T17:00:00.123456789+08:00',
          },
        ],
        quota: {
          observedAt: new Date((nowSeconds - 60) * 1_000).toISOString(),
          fiveHour: {
            status: null,
            usedPercentage: null,
            resetsAt: null,
          },
          sevenDay: {
            status: 'rejected',
            usedPercentage: 100,
            resetsAt: nowSeconds + 172_800,
          },
        },
      },
    ],
  }

  act(() => {
    root?.render(
      <QuotaPanel
        cliProxyApi={proxyUsage}
        nowSeconds={nowSeconds}
        quotas={{ claude: null, codex: null }}
      />,
    )
  })

  expect(proxyAccountPanelState(container)).toEqual({
    accounts: [
      [
        'Cedar',
        'active: ready',
        [
          ['42%', '1h0m'],
          ['68%', '1d0h'],
        ],
        'Observed 2h ago · 2027-01-15T06:00:00.000Z',
      ],
      [
        'Maple',
        'error: weekly quota exhausted · unavailable · retry after 1h0m',
        [
          ['--', '--'],
          ['100%', '2d0h'],
        ],
        'Observed 1m ago · 2027-01-15T07:59:00.000Z',
      ],
    ],
    remaining:
      'Remaining total5h 58.0% (1/2 accounts) · 7d 32.0% (2/2 accounts)',
  })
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

it('does not estimate a proxy total when an account has no utilization', () => {
  const nowSeconds = 1_800_000_000
  const proxyUsage: CliproxyApiUsage = {
    error: null,
    accounts: [
      {
        id: 'fixture-account-cedar',
        label: 'Cedar',
        status: 'active',
        statusMessage: null,
        disabled: false,
        unavailable: false,
        nextRetryAfter: null,
        cooldowns: null,
        quota: {
          observedAt: null,
          fiveHour: {
            status: null,
            usedPercentage: null,
            resetsAt: nowSeconds + 3_600,
          },
          sevenDay: {
            status: null,
            usedPercentage: null,
            resetsAt: null,
          },
        },
      },
    ],
  }
  act(() => {
    root?.render(
      <QuotaPanel
        cliProxyApi={proxyUsage}
        nowSeconds={nowSeconds}
        quotas={{ claude: null, codex: null }}
      />,
    )
  })

  expect(incompleteProxyPanelState(container)).toEqual({
    total: 'Remaining total5h -- (0/1 accounts) · 7d -- (0/1 accounts)',
    quota: [
      ['--', '1h0m'],
      ['--', '--'],
    ],
    observed: 'Quota not recorded',
  })
})
