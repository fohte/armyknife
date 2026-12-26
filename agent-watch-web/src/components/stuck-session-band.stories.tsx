import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { PaneSnapshot } from '#components/pane-snapshot'
import { StuckSessionBand } from '#components/stuck-session-band'

const pane = (
  <PaneSnapshot
    repo="example/service"
    snapshot={{
      content: 'Agent CLI 1.2.3\nWaiting for input…',
      capturedAt: '2026-01-01T05:32:00.000Z',
      location: 'sample:2.1',
    }}
    loading={false}
    error={null}
    isMobile={false}
    onRefresh={() => undefined}
  />
)

const desktopDecorator: Decorator = (Story) => (
  <div className="conversation-pane" style={{ width: 800 }}>
    <Story />
  </div>
)

const phoneDecorator: Decorator = (Story) => (
  <div className="conversation-pane" data-mobile="true" style={{ width: 390 }}>
    <Story />
  </div>
)

const meta = {
  component: StuckSessionBand,
  args: {
    startedAt: '2026-01-01T05:32:00.000Z',
    startKind: 'resumed',
    isMobile: false,
    canOpenInTerminal: true,
    paneVisible: false,
    pane,
    onTogglePane: () => undefined,
    onOpenInTerminal: () => undefined,
    onRetry: () => undefined,
    onClose: () => undefined,
  },
} satisfies Meta<typeof StuckSessionBand>

export default meta
type Story = StoryObj<typeof meta>

export const PaneIsHidden: Story = {
  name: 'The stuck session shows its actions while the pane is hidden',
  decorators: [desktopDecorator],
}

export const PaneIsShown: Story = {
  name: 'The stuck session shows the captured pane',
  args: { paneVisible: true },
  decorators: [desktopDecorator],
}

export const PhoneShowsTheStuckSession: Story = {
  name: 'The phone layout keeps the stuck session actions reachable',
  args: { isMobile: true },
  decorators: [phoneDecorator],
}
