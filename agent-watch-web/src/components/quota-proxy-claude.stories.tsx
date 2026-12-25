import type { Meta, StoryObj } from '@storybook/react-vite'

import type { CliproxyApiAccount } from '#agent-usage'
import { QuotaProxyClaude } from '#components/quota-proxy-claude'

const nowSeconds = 1_794_832_000

function account(
  id: string,
  quota: CliproxyApiAccount['quota'],
): CliproxyApiAccount {
  return {
    id,
    label: null,
    status: null,
    statusMessage: null,
    disabled: false,
    unavailable: false,
    nextRetryAfter: null,
    cooldowns: [],
    quota,
  }
}

const noQuota = { status: null, usedPercentage: null, resetsAt: null }

type FiveHour = CliproxyApiAccount['quota']['fiveHour']

const accountsWith = (mainFiveHour: FiveHour, subFiveHour: FiveHour) => [
  {
    ...account('main@example.com', {
      observedAt: new Date(nowSeconds * 1_000).toISOString(),
      fiveHour: mainFiveHour,
      sevenDay: {
        status: 'rejected',
        usedPercentage: 100,
        resetsAt: nowSeconds + 262_800,
      },
    }),
    status: 'error',
    unavailable: true,
    cooldowns: [
      {
        reason: 'quota',
        retry_at: new Date((nowSeconds + 262_800) * 1_000).toISOString(),
      },
    ],
  },
  account('sub@example.com', {
    observedAt: new Date((nowSeconds - 9 * 3_600) * 1_000).toISOString(),
    fiveHour: subFiveHour,
    sevenDay: {
      status: 'allowed',
      usedPercentage: 30,
      resetsAt: nowSeconds + 439_200,
    },
  }),
]

const accounts = accountsWith(null, null)

const meta = {
  component: QuotaProxyClaude,
  args: { accounts, nowSeconds },
  decorators: [
    (Story) => (
      <div className="quota-panel" style={{ width: '240px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof QuotaProxyClaude>

export default meta
type Story = StoryObj<typeof meta>

export const AccountsAreCollapsedIntoOneRow: Story = {
  name: 'The claude row pools the accounts and hides them by default',
}

export const AccountsAreListedWhenOpen: Story = {
  name: 'The opened row shows only 7d for accounts with no 5h window',
  args: { defaultOpen: true },
}

export const UnknownFiveHourWindowIsFlagged: Story = {
  name: 'The opened row flags an account whose 5h window is unknown',
  args: { accounts: accountsWith(null, noQuota), defaultOpen: true },
}

export const FiveHourWindowIsPooled: Story = {
  name: 'The opened row pools 5h and marks the unknown account that used up 7d',
  args: {
    accounts: accountsWith(noQuota, {
      status: 'allowed',
      usedPercentage: 40,
      resetsAt: nowSeconds + 7_800,
    }),
    defaultOpen: true,
  },
}

const accountsWithIssues = [
  ...accounts,
  {
    ...account('team@example.com', {
      observedAt: null,
      fiveHour: noQuota,
      sevenDay: noQuota,
    }),
    status: 'error',
  },
  {
    ...account('spare@example.com', {
      observedAt: null,
      fiveHour: noQuota,
      sevenDay: noQuota,
    }),
    unavailable: true,
    nextRetryAfter: new Date((nowSeconds + 840) * 1_000).toISOString(),
  },
  {
    ...account('old@example.com', {
      observedAt: null,
      fiveHour: noQuota,
      sevenDay: noQuota,
    }),
    disabled: true,
  },
  account('new@example.com', {
    observedAt: null,
    fiveHour: noQuota,
    sevenDay: noQuota,
  }),
]

export const IssuesAreCountedInTheHeading: Story = {
  name: 'The heading counts accounts with issues in the color of the worst one',
  args: { accounts: accountsWithIssues },
}

export const IssuesAreNamedWhenOpen: Story = {
  name: 'The opened row names each issue instead of showing quota rows',
  args: { accounts: accountsWithIssues, defaultOpen: true },
}
