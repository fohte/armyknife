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

const accounts = [
  account('main@example.com', {
    observedAt: new Date(nowSeconds * 1_000).toISOString(),
    fiveHour: { status: null, usedPercentage: null, resetsAt: null },
    sevenDay: {
      status: 'allowed',
      usedPercentage: 62,
      resetsAt: nowSeconds + 262_800,
    },
  }),
  account('sub@example.com', {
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
  }),
]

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
  name: 'The opened row lists each account, flagging the one without a 5h limit',
  args: { defaultOpen: true },
}
