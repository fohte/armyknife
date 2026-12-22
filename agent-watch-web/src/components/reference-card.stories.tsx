import type { Meta, StoryObj } from '@storybook/react-vite'

import { ReferenceCard } from '#components/reference-card'
import { sessionBubbleIcon } from '#components/session-reference-state'

const content = {
  icon: sessionBubbleIcon,
  reference: 'P3 tq-2051',
  side: 'example/service',
  title: 'Decide how long delivery logs are kept',
  state: { color: 'var(--aw-color-warning)', label: 'Question' },
  meta: 'Is 30 days enough? · 4m',
  hint: 'Click to open · ⌘-click to open beside',
  actionLabel: 'Open session',
}

const meta = {
  component: ReferenceCard,
  args: { content },
} satisfies Meta<typeof ReferenceCard>

export default meta
type Story = StoryObj<typeof meta>

export const Details: Story = {
  name: 'The card shows the title and state of the reference',
}

export const LongDetail: Story = {
  args: {
    content: {
      ...content,
      meta: 'The delivery log now keeps every attempt, including the ones that were retried after a timeout. '.repeat(
        4,
      ),
    },
  },
  name: 'A long detail stops after three lines',
}

export const WithBody: Story = {
  args: {
    content: {
      ...content,
      body: (
        <p style={{ margin: 0, padding: '5px 12px 0' }}>
          Delete one notification and check that it is sent again.
        </p>
      ),
    },
  },
  name: 'A kind can add its own content under the state',
}

export const Loading: Story = {
  args: { content: { ...content, status: 'loading' } },
  name: 'The card keeps the reference while its details load',
}

export const Failed: Story = {
  args: { content: { ...content, status: 'failed' } },
  name: 'The card says the link still works when the details fail to load',
}

export const InSheet: Story = {
  args: { action: { href: '#open' } },
  name: 'In a sheet the card ends with a button instead of a hint',
}

export const FailedInSheet: Story = {
  args: {
    action: { href: '#open' },
    content: { ...content, status: 'failed' },
  },
  name: 'In a sheet a failed card does not suggest hovering',
}
