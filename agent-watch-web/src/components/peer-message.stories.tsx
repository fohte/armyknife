import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { PeerMessage } from '#components/peer-message'
import { longPeerSessionTitle } from '#components/peer-message-fixtures.test'
import type { ChatItem, SessionLinkTarget } from '#types'

type PeerItem = Extract<ChatItem, { type: 'peer' }>

const target: SessionLinkTarget = {
  id: 'linked-session',
  title: 'Build verification',
  category: 'in_progress',
  task: null,
  repo: 'example/project',
}
const endedTarget: SessionLinkTarget = {
  ...target,
  id: 'ended-session',
  title: longPeerSessionTitle,
  isEnded: true,
  endedAt: null,
}

const message: PeerItem = {
  type: 'peer',
  direction: 'from',
  session_id: target.id,
  timestamp: '2026-06-01T12:00:00Z',
  content: [{ type: 'text', text: 'The fictional test output passed.' }],
}

function sessionLinks(isMobile: boolean): Decorator {
  return (Story) => (
    <div
      style={{
        boxSizing: 'border-box',
        width: '100%',
        maxWidth: isMobile ? 390 : 672,
        padding: 16,
        background: 'var(--aw-bg-app)',
      }}
    >
      <MarkdownSessionLinksProvider
        sessions={[target, endedTarget]}
        isMobile={isMobile}
      >
        <Story />
      </MarkdownSessionLinksProvider>
    </div>
  )
}

const meta = {
  component: PeerMessage,
  args: { message, now: new Date('2026-06-01T12:30:00Z') },
  decorators: [sessionLinks(false)],
} satisfies Meta<typeof PeerMessage>

export default meta
type Story = StoryObj<typeof meta>

const onIPhone = {
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  decorators: [sessionLinks(true)],
}

const sent: PeerItem = {
  ...message,
  direction: 'to',
  content: [{ type: 'text', text: 'Please inspect the fictional branch.' }],
}

const failedToEndedSession: PeerItem = {
  ...sent,
  session_id: endedTarget.id,
  failed: true,
  content: [
    {
      type: 'text',
      text: 'Please inspect the fictional branch and report which sample checks failed before the release.',
    },
  ],
}

export const PeerMessageArrivesFromAnotherSession: Story = {
  name: 'A received message folds into one bright row',
}

export const PeerMessageArrivesOnIPhone: Story = {
  name: 'A received message folds into two rows on an iPhone',
  ...onIPhone,
}

export const PeerMessageIsSentToAnotherSession: Story = {
  name: 'A sent message folds into one gray row',
  args: { message: sent },
}

export const PeerMessageIsSentOnIPhone: Story = {
  name: 'A sent message folds into two gray rows on an iPhone',
  args: { message: sent },
  ...onIPhone,
}

export const PeerMessageDeliveryFails: Story = {
  name: 'A failed send to an ended session cuts its long title and keeps Failed',
  args: { message: failedToEndedSession },
}

export const PeerMessageDeliveryFailsOnIPhone: Story = {
  name: 'A failed send with a long title fits the iPhone width',
  args: { message: failedToEndedSession },
  ...onIPhone,
}

const opened = {
  defaultOpen: true,
  message: {
    ...message,
    content: [
      {
        type: 'text',
        text: '<sample-report>\n\n## Build **result**\n\n- 24 tests passed\n- The sample value appears\n</sample-report>',
      },
      { type: 'image', source: '/missing.png', available: false },
      { type: 'file', name: 'fixture-peer-layout.html' },
    ],
  } satisfies PeerItem,
}

export const PeerMessageIsOpen: Story = {
  name: 'An opened message shows its full text, image and file under the row',
  args: opened,
}

export const PeerMessageIsOpenOnIPhone: Story = {
  name: 'An opened message sits apart from its two rows on an iPhone',
  args: opened,
  ...onIPhone,
}

export const PeerMessageShowsPreviousDay: Story = {
  name: 'A message sent the previous day shows its date in the row',
  args: {
    message: {
      ...message,
      timestamp: new Date(2030, 8, 11, 18, 58).toISOString(),
    },
    now: new Date(2030, 8, 12, 12),
  },
}

export const PeerMessageHasNoText: Story = {
  name: 'A message without text leaves its first line empty',
  args: {
    message: {
      ...message,
      content: [{ type: 'file', name: 'fixture-peer-layout.html' }],
    },
  },
}

export const PeerMessageNamesAnUnrecordedSession: Story = {
  name: 'A session with no record is named in plain text',
  args: {
    message: {
      ...sent,
      session_id: 'fixture-untracked-session',
      session_title: 'Update the sample guide',
    },
  },
}

export const PeerMessageNamesArmyknife: Story = {
  name: 'A notification names armyknife as its source',
  args: { message: { ...message, session_id: 'unknown' } },
}
