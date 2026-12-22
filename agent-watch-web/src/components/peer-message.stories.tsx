import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { PeerMessage } from '#components/peer-message'
import { longPeerSessionTitle } from '#components/peer-message-fixtures.test'
import type { ChatItem, SessionLinkTarget } from '#types'

const target: SessionLinkTarget = {
  id: 'linked-session',
  title: 'Build verification',
  task: null,
  repo: 'example/project',
}
const longDestinationTarget = { ...target, title: longPeerSessionTitle }

const longDestinationDecorator: Decorator = (Story) => (
  <MarkdownSessionLinksProvider sessions={[longDestinationTarget]}>
    <Story />
  </MarkdownSessionLinksProvider>
)

const meta = {
  component: PeerMessage,
  args: {
    message: {
      type: 'peer',
      direction: 'from',
      session_id: target.id,
      content: [
        { type: 'text', text: 'Please review the fictional test output.' },
      ],
    } satisfies Extract<ChatItem, { type: 'peer' }>,
    onSelectSession: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        style={{
          boxSizing: 'border-box',
          width: 'min(100%, 672px)',
          minWidth: 0,
          maxWidth: '672px',
          padding: 24,
          background: 'var(--aw-bg-app)',
        }}
      >
        <MarkdownSessionLinksProvider sessions={[target]}>
          <Story />
        </MarkdownSessionLinksProvider>
      </div>
    ),
  ],
} satisfies Meta<typeof PeerMessage>

export default meta
type Story = StoryObj<typeof meta>

const longDestinationArgs = {
  message: {
    type: 'peer',
    direction: 'to',
    session_id: target.id,
    timestamp: '2026-06-01T12:00:00Z',
    content: [{ type: 'text', text: 'Please inspect the fictional preview.' }],
  } satisfies Extract<ChatItem, { type: 'peer' }>,
}

export const PeerMessageArrivesFromAnotherSession: Story = {
  name: 'A peer message shows its source on the left',
}

export const PeerMessageArrivesOnIPhone: Story = {
  name: 'An incoming peer message fits the iPhone conversation width',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const PeerMessageIsSentToAnotherSession: Story = {
  name: 'A peer message shows its destination on the right',
  args: {
    message: {
      type: 'peer',
      direction: 'to',
      session_id: target.id,
      content: [{ type: 'text', text: 'Please inspect the fictional branch.' }],
    },
  },
}

export const PeerMessageIsSentOnIPhone: Story = {
  name: 'An outgoing peer message uses a wider dashed iPhone card',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  args: {
    message: {
      type: 'peer',
      direction: 'to',
      session_id: target.id,
      content: [{ type: 'text', text: 'Please inspect the fictional branch.' }],
    },
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const PeerMessageDeliveryFails: Story = {
  name: 'A failed peer message shows its destination and body',
  args: {
    message: {
      type: 'peer',
      direction: 'to',
      session_id: target.id,
      content: [
        { type: 'text', text: 'The fictional request could not be sent.' },
      ],
      failed: true,
    },
  },
}

export const PeerMessageNamesAnUntrackedSession: Story = {
  name: 'A peer message shows an untracked session ID as plain text',
  args: {
    message: {
      type: 'peer',
      direction: 'to',
      session_id: 'fixture-untracked-session',
      content: [{ type: 'text', text: 'Please inspect the fictional branch.' }],
    },
  },
}

export const PeerMessageLongDestinationName: Story = {
  name: 'A long destination name is cut to one line with an ellipsis',
  args: longDestinationArgs,
  decorators: [longDestinationDecorator],
}

export const PeerMessageLongDestinationNameOnIPhone: Story = {
  name: 'A long destination name stays on one line on an iPhone',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  args: longDestinationArgs,
  decorators: [
    longDestinationDecorator,
    (Story) => (
      <div
        className="story-mobile-layout"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const PeerMessageNamesArmyknife: Story = {
  name: 'A peer notification identifies armyknife as its source',
  args: {
    message: {
      type: 'peer',
      direction: 'from',
      session_id: 'unknown',
      content: [{ type: 'text', text: 'The fictional result is ready.' }],
    },
  },
}

export const PeerMessageShowsPreviousDay: Story = {
  name: 'A peer message shows its date when it was sent the previous day',
  args: {
    message: {
      type: 'peer',
      direction: 'from',
      session_id: target.id,
      timestamp: new Date(2030, 8, 11, 18, 58).toISOString(),
      content: [{ type: 'text', text: 'Please review the fictional changes.' }],
    } satisfies Extract<ChatItem, { type: 'peer' }>,
  },
  render: (args) => <PeerMessage {...args} now={new Date(2030, 8, 12, 12)} />,
}
