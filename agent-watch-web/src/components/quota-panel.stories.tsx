import type { Meta, StoryObj } from '@storybook/react-vite'

import type { CliproxyApiUsage, EngineQuota } from '#agent-usage'
import { QuotaPanel } from '#components/quota-panel'

const nowSeconds = 1_794_832_000

const claudeQuota: EngineQuota = {
  engine: 'claude',
  rateLimits: {
    fiveHour: {
      usedPercentage: 41,
      resetsAt: nowSeconds + 7_800,
      windowSeconds: 18_000,
    },
    sevenDay: {
      usedPercentage: 76,
      resetsAt: nowSeconds + 136_800,
      windowSeconds: 604_800,
    },
  },
  observedAt: '2026-11-16T12:00:00Z',
}

const codexQuota: EngineQuota = {
  engine: 'codex',
  rateLimits: {
    fiveHour: {
      usedPercentage: 88,
      resetsAt: nowSeconds + 2_820,
      windowSeconds: 18_000,
    },
    sevenDay: {
      usedPercentage: 35,
      resetsAt: nowSeconds + 360_000,
      windowSeconds: 604_800,
    },
  },
  observedAt: '2026-11-16T12:00:00Z',
}

const expiredClaudeQuota: EngineQuota = {
  ...claudeQuota,
  rateLimits: {
    fiveHour: {
      usedPercentage: 95,
      resetsAt: nowSeconds - 60,
      windowSeconds: 18_000,
    },
    sevenDay: claudeQuota.rateLimits.sevenDay,
  },
}

const cliProxyApiUsage: CliproxyApiUsage = {
  error: null,
  accounts: [
    {
      id: 'main@example.com',
      label: null,
      status: null,
      statusMessage: null,
      disabled: false,
      unavailable: false,
      nextRetryAfter: null,
      cooldowns: [],
      quota: {
        observedAt: new Date(nowSeconds * 1_000).toISOString(),
        fiveHour: { status: null, usedPercentage: null, resetsAt: null },
        sevenDay: {
          status: 'allowed',
          usedPercentage: 62,
          resetsAt: nowSeconds + 262_800,
        },
      },
    },
    {
      id: 'sub@example.com',
      label: null,
      status: null,
      statusMessage: null,
      disabled: false,
      unavailable: false,
      nextRetryAfter: null,
      cooldowns: [],
      quota: {
        observedAt: new Date((nowSeconds - 9 * 3_600) * 1_000).toISOString(),
        fiveHour: {
          status: 'allowed',
          usedPercentage: 40,
          resetsAt: nowSeconds + 7_800,
        },
        sevenDay: {
          status: 'allowed',
          usedPercentage: 30,
          resetsAt: nowSeconds + 439_200,
        },
      },
    },
  ],
}

const meta = {
  component: QuotaPanel,
  args: {
    quotas: { claude: claudeQuota, codex: codexQuota },
    nowSeconds,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '240px', background: '#171717' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof QuotaPanel>

export default meta
type Story = StoryObj<typeof meta>

export const BothEnginesShowTheirWindows: Story = {
  name: 'The panel shows 5h and 7d quota for both engines',
}

export const ProxyAccountsArePooledIntoTheClaudeRow: Story = {
  name: 'The claude row pools the proxy accounts and keeps them collapsed',
  args: { cliProxyApi: cliProxyApiUsage },
}

export const ProxyAccountsAreListedWhenOpened: Story = {
  name: 'The claude row lists each proxy account, one with an unknown 5h',
  args: { cliProxyApi: cliProxyApiUsage, proxyDefaultOpen: true },
}

export const MobileProxyAccountsAreListedWhenOpened: Story = {
  name: 'The opened proxy accounts keep a tall tap target in the mobile drawer',
  args: {
    cliProxyApi: cliProxyApiUsage,
    proxyDefaultOpen: true,
    isMobile: true,
  },
}

export const ProxyRefreshFailed: Story = {
  name: 'The panel reports a proxy refresh failure beside direct quotas',
  args: {
    cliProxyApi: { accounts: [], error: 'CLIProxyAPI returned HTTP 401' },
  },
}

export const UsageAheadOfPaceIsHighlighted: Story = {
  name: 'The panel highlights usage that is ahead of pace',
  args: {
    quotas: {
      claude: {
        ...claudeQuota,
        rateLimits: {
          ...claudeQuota.rateLimits,
          fiveHour: {
            usedPercentage: 93,
            resetsAt: nowSeconds + 7_800,
            windowSeconds: 18_000,
          },
        },
      },
      codex: null,
    },
  },
}

export const LongForecastKeepsResetColumnAligned: Story = {
  name: 'The reset times align at the right edge beside long forecasts',
  args: {
    quotas: {
      claude: {
        ...claudeQuota,
        rateLimits: {
          ...claudeQuota.rateLimits,
          fiveHour: {
            usedPercentage: 100,
            resetsAt: nowSeconds + 17_100,
            windowSeconds: 18_000,
          },
        },
      },
      codex: codexQuota,
    },
  },
}

export const QuotaHasNotBeenRecorded: Story = {
  name: 'The panel shows placeholders before quota is recorded',
  args: { quotas: null },
}

export const UsageRequestFailed: Story = {
  name: 'The panel explains when usage cannot be loaded',
  args: { quotas: null, error: true },
}

export const RefreshFailedWithStaleQuota: Story = {
  name: 'The panel labels retained quota after a refresh failure',
  args: { error: true },
}

export const ExpiredFiveHourQuota: Story = {
  name: 'The panel hides an expired 5h quota until a fresh snapshot arrives',
  args: { quotas: { claude: expiredClaudeQuota, codex: null } },
}

export const MobileQuotaPanel: Story = {
  name: 'The panel uses compact insets in the mobile drawer',
  args: { isMobile: true },
}
