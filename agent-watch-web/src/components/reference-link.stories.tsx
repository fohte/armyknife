import type { Meta, StoryObj } from '@storybook/react-vite'

import { ReferenceLink } from '#components/reference-link'
import { sessionBubbleIcon } from '#components/session-reference-state'

const state = {
  icon: sessionBubbleIcon,
  color: 'var(--aw-color-neutral)',
  label: 'Session',
}

const card = {
  icon: sessionBubbleIcon,
  reference: '3f2a91c0',
  title: 'Decide how long delivery logs are kept',
  state: { color: 'var(--aw-color-neutral)', label: 'Stopped' },
  hint: 'Click to open · ⌘-click to open beside',
  actionLabel: 'Open session',
}

const meta = {
  component: ReferenceLink,
  args: { href: '#reference', card, children: '3f2a91c0' },
} satisfies Meta<typeof ReferenceLink>

export default meta
type Story = StoryObj<typeof meta>

export const AsWritten: Story = {
  name: 'The link keeps the reference as written',
}

export const IdentifierAndTitle: Story = {
  render: (args) => (
    <ReferenceLink
      href={args.href}
      card={args.card}
      state={state}
      identifier="tq-2048"
      title="Make the retry limit configurable"
    />
  ),
  name: 'The link shows a state icon, the ID and the title',
}

export const IdentifierOnly: Story = {
  render: (args) => (
    <ReferenceLink
      href={args.href}
      card={args.card}
      state={state}
      identifier="3f2a91c0"
    />
  ),
  name: 'Without a title the link shows the icon and the ID',
}

export const CardIsOpen: Story = {
  args: { open: true },
  name: 'Hovering the link opens its card',
}

export const SheetIsOpen: Story = {
  args: { open: true, sheet: true },
  name: 'On a phone the card opens in a bottom sheet',
}
