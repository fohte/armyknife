import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionLink } from '#components/session-link'
import type { SessionLinkTarget } from '#types'

const session: SessionLinkTarget = {
  id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
  category: 'needs_action',
  kind: 'Question',
  title: 'Decide how long delivery logs are kept',
  preview: 'Is 30 days enough?',
  elapsedSeconds: 240,
  task: { number: 2051, priority: 3 },
  repo: 'sample-org/example-service',
}

const meta = {
  component: SessionLink,
  args: {
    children: session.id,
    session,
    titled: true,
  },
} satisfies Meta<typeof SessionLink>

export default meta
type Story = StoryObj<typeof meta>

export const AwaitsAnswer: Story = {
  name: 'A session awaiting an answer has a yellow question mark',
}

export const Working: Story = {
  args: { session: { ...session, category: 'in_progress', kind: null } },
  name: 'A working session has blue dots',
}

export const Failed: Story = {
  args: { session: { ...session, kind: 'Error' } },
  name: 'A failed session has a red exclamation mark',
}

export const Stopped: Story = {
  args: { session: { ...session, kind: 'Stopped' } },
  name: 'A stopped session has a plain gray bubble',
}

export const Untitled: Story = {
  args: { session: { ...session, title: '' } },
  name: 'A session without a title shows the start of its ID',
}

export const AsWritten: Story = {
  args: { titled: false },
  name: 'Inside code the link keeps the session ID',
}

export const CardIsOpen: Story = {
  args: { open: true },
  name: 'The open card shows the session task, repository and state',
}

export const SheetIsOpen: Story = {
  args: { open: true, sheet: true },
  name: 'On a phone the card has a button that opens the session',
}

export const LongRepositoryOwner: Story = {
  args: {
    open: true,
    session: {
      ...session,
      repo: 'an-extraordinarily-long-owner-name-for-the-hover-card/repository-name',
    },
  },
  name: 'The open card shortens a long repository owner',
}

export const SessionHasNoTask: Story = {
  args: {
    open: true,
    session: { ...session, task: null, repo: '' },
  },
  name: 'The card of a session without a task starts with its ID',
}
