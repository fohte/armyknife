import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { SessionLink } from '#components/session-link'
import type { ReferenceEntry } from '#reference-store'
import {
  createReferencedSessionStore,
  ReferencedSessionsContext,
} from '#referenced-sessions'
import type { Session, SessionLinkTarget } from '#types'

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

const closedSession: Session = {
  id: 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb',
  category: 'done',
  isEnded: true,
  isClosed: true,
  isPaused: false,
  kind: null,
  title: 'Rotate the delivery log bucket',
  preview: null,
  elapsedSeconds: 0,
  updatedAt: new Date(Date.now() - 2 * 60 * 60 * 1000).toISOString(),
  unread: false,
  task: { id: 'sample-task', number: 2051, title: 'Rotate logs', priority: 3 },
  repo: 'sample-org/example-service',
  project: 'example-service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

function listed(target: SessionLinkTarget): Decorator {
  return (Story) => (
    <MarkdownSessionLinksProvider sessions={[target]}>
      <Story />
    </MarkdownSessionLinksProvider>
  )
}

// A reference in text to a session the list does not show.
function textReference(
  lookup: ReferenceEntry<Session>,
): NonNullable<Story['render']> {
  return ({ titled, open, sheet }) => (
    <ReferencedSessionsContext.Provider
      value={{
        store: { ...createReferencedSessionStore(), get: () => lookup },
        open: () => undefined,
      }}
    >
      <SessionLink
        sessionId={closedSession.id}
        titled={titled}
        open={open}
        sheet={sheet}
      >
        {closedSession.id}
      </SessionLink>
    </ReferencedSessionsContext.Provider>
  )
}

const closed = textReference({ status: 'found', value: closedSession })
const loading = textReference({ status: 'loading' })
const failed = textReference({ status: 'failed' })

const meta = {
  component: SessionLink,
  args: {
    children: session.id,
    sessionId: session.id,
    titled: true,
  },
  decorators: [listed(session)],
} satisfies Meta<typeof SessionLink>

export default meta
type Story = StoryObj<typeof meta>

export const AwaitsAnswer: Story = {
  name: 'A session awaiting an answer has a yellow question mark',
}

export const Working: Story = {
  decorators: [listed({ ...session, category: 'in_progress', kind: null })],
  name: 'A working session has blue dots',
}

export const Failed: Story = {
  decorators: [listed({ ...session, kind: 'Error' })],
  name: 'A failed session has a red exclamation mark',
}

export const Stopped: Story = {
  decorators: [listed({ ...session, kind: 'Stopped' })],
  name: 'A stopped session has a plain gray bubble',
}

export const Untitled: Story = {
  decorators: [listed({ ...session, title: '' })],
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
  args: { open: true },
  decorators: [
    listed({
      ...session,
      repo: 'an-extraordinarily-long-owner-name-for-the-hover-card/repository-name',
    }),
  ],
  name: 'The open card shortens a long repository owner',
}

export const SessionHasNoTask: Story = {
  args: { open: true },
  decorators: [listed({ ...session, task: null, repo: '' })],
  name: 'The card of a session without a task starts with its ID',
}

export const Closed: Story = {
  render: closed,
  name: 'A closed session has a gray bubble with a cross',
}

export const ClosedCardIsOpen: Story = {
  render: closed,
  args: { open: true },
  name: 'The card of a closed session shows how long ago it ran',
}

export const ClosedSheetIsOpen: Story = {
  render: closed,
  args: { open: true, sheet: true },
  name: 'On a phone a closed session offers to read its conversation',
}

export const LookingUp: Story = {
  render: loading,
  args: { open: true },
  name: 'A session being looked up shows the start of its ID and a loading card',
}

export const LookupFailed: Story = {
  render: failed,
  args: { open: true },
  name: 'A failed lookup says so in the card and keeps the link',
}

export const LookingUpInsideCode: Story = {
  render: loading,
  args: { titled: false },
  name: 'Inside code a session being looked up keeps its ID',
}
