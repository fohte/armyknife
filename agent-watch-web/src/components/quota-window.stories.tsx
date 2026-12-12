import type { Meta, StoryObj } from '@storybook/react-vite'

import { QuotaWindow } from '#components/quota-window'

const nowSeconds = 1_794_832_000

const meta = {
  component: QuotaWindow,
  args: {
    engine: 'claude',
    label: '5h',
    nowSeconds,
    window: {
      usedPercentage: 41,
      resetsAt: nowSeconds + 7_800,
      windowSeconds: 18_000,
    },
  },
  decorators: [
    (Story) => (
      <div className="quota-panel" style={{ width: '240px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof QuotaWindow>

export default meta
type Story = StoryObj<typeof meta>

export const WindowShowsUsageAndForecast: Story = {
  name: 'The window shows used quota, the pace marker and the forecast',
}

export const WindowWithoutAValueShowsPlaceholders: Story = {
  name: 'The window shows placeholders when no value is known',
  args: { window: null },
}

export const SegmentsStackIntoTheUsedBar: Story = {
  name: 'The bar stacks per-account segments up to the used share',
  args: {
    segments: [
      { accountId: 'main@example.com', widthPercentage: 31, opacity: 1 },
      { accountId: 'sub@example.com', widthPercentage: 20, opacity: 0.5 },
    ],
    window: {
      usedPercentage: 51,
      resetsAt: nowSeconds + 7_800,
      windowSeconds: 18_000,
    },
  },
}
