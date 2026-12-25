import '#components/conversation-pane.css'

import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ReactNode } from 'react'

import { OwnMessageBand } from '#components/own-message-band'
import { OwnMessageLoading } from '#components/own-message-loading'

function Pane({
  mobile = false,
  children,
}: {
  mobile?: boolean
  children: ReactNode
}) {
  return (
    <div
      className="conversation-pane"
      data-mobile={mobile ? 'true' : undefined}
      style={{ width: mobile ? 'min(390px, 100%)' : '100%', height: '200px' }}
    >
      <div className="conversation-timeline-area">
        <div className="conversation-scroll" />
        {children}
      </div>
    </div>
  )
}

const band = (
  <OwnMessageBand
    time="11:30"
    text="Make the log output consistent."
    previousDisabled={false}
    nextDisabled={false}
    onSelect={() => undefined}
    onPrevious={() => undefined}
    onNext={() => undefined}
    onWheel={() => undefined}
    onFocusLost={() => undefined}
  />
)

const meta = {
  component: OwnMessageLoading,
} satisfies Meta<typeof OwnMessageLoading>

export default meta
type Story = StoryObj<typeof meta>

export const Desktop: Story = {
  name: 'The desktop placeholder covers the top of the conversation',
  render: () => (
    <Pane>
      <OwnMessageLoading />
    </Pane>
  ),
}

export const DesktopBelowBand: Story = {
  name: 'The desktop placeholder sits right below the band',
  render: () => (
    <Pane>
      {band}
      <OwnMessageLoading />
    </Pane>
  ),
}

export const IPhone: Story = {
  name: 'The iPhone placeholder covers the top of the conversation',
  render: () => (
    <Pane mobile>
      <OwnMessageLoading />
    </Pane>
  ),
}

export const IPhoneBelowBand: Story = {
  name: 'The iPhone placeholder sits right below the band',
  render: () => (
    <Pane mobile>
      {band}
      <OwnMessageLoading />
    </Pane>
  ),
}
