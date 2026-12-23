import type { Meta, StoryObj } from '@storybook/react-vite'
import { http, HttpResponse } from 'msw'

import { InboxConversationPanes } from '#components/inbox-conversation-panes'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  isPaused: false,
  category: 'needs_action',
  kind: 'Review',
  title: 'Review the retry policy',
  preview: 'The retry behavior is ready for review.',
  elapsedSeconds: 30,
  unread: true,
  task: null,
  repo: 'example/service',
  project: 'service reliability',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const inboxProps = {
  sessions: [session],
  selectedId: session.id,
  loaded: true,
  error: null,
  connectionError: null,
  lastUpdatedAt: new Date(2026, 0, 1, 22, 0).getTime(),
  showAllInProgress: false,
  onShowMore: () => undefined,
  showAllWaiting: false,
  onShowMoreWaiting: () => undefined,
  onSelect: () => undefined,
  laterExpanded: false,
  onToggleLater: () => undefined,
  onLater: () => undefined,
  onToggleToday: () => undefined,
  todaySessions: [],
  onSelectToday: () => undefined,
  inProgressExpanded: false,
  onToggleInProgress: () => undefined,
  waitingExpanded: true,
  onToggleWaiting: () => undefined,
  doneExpanded: false,
  onToggleDone: () => undefined,
  onCloseDone: () => undefined,
}

const actionsHandler = (message: boolean) =>
  http.get('/api/sessions/:sessionId/actions', () =>
    HttpResponse.json({
      message,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: true,
      rewind: false,
    }),
  )

const meta = {
  component: InboxConversationPanes,
  args: {
    inboxProps,
    selectedSession: session,
    sessionRefreshRevisions: new Map([[session.id, 0]]),
    isMobile: false,
    showMobileConversation: false,
    onBack: () => undefined,
    onLater: () => undefined,
    onCloseSession: () => undefined,
    onSelectSession: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        style={{
          width: '100%',
          maxWidth: '100vw',
          height: '800px',
          display: 'flex',
        }}
      >
        <Story />
      </div>
    ),
  ],
  parameters: {
    msw: {
      // Keyed so that a story can override a single handler.
      handlers: {
        actions: actionsHandler(false),
        others: [
          http.get('/api/sessions/:sessionId/messages', () =>
            HttpResponse.json({
              messages: [
                {
                  type: 'assistant',
                  text: 'The retry policy is ready for review.',
                },
              ],
              backgroundTasks: [],
              start: 0,
              total: 1,
              hasUnansweredProposal: false,
              activeQuestionIndex: null,
            }),
          ),
          http.get('/api/sessions/:sessionId/work-type', () =>
            HttpResponse.json({
              status: {
                session_id: 'sample-session',
                engine: 'claude',
                work_type: null,
                pinned: false,
                persistent: null,
                current_skill_path: null,
                current_skill_version: null,
                version_in_context: null,
                context_skill_name: null,
                injected_at: null,
                delivery_next_part: null,
                delivery_parts: null,
                error: null,
                status: 'not_persistent',
              },
              workTypes: [],
              skillModifiedAt: null,
            }),
          ),
          http.get(
            '/api/sessions/:sessionId/messages/events',
            () =>
              new HttpResponse(
                new ReadableStream({
                  start(controller) {
                    controller.enqueue(
                      new TextEncoder().encode(': connected\n\n'),
                    )
                  },
                }),
                { headers: { 'Content-Type': 'text/event-stream' } },
              ),
          ),
        ],
      },
    },
  },
} satisfies Meta<typeof InboxConversationPanes>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopShowsTheInboxAndConversation: Story = {
  name: 'The desktop shows the inbox beside the selected conversation',
}

export const NarrowDesktopOverlaysTheSessionInfo: Story = {
  name: 'The narrow desktop overlays the session info on the conversation',
  args: {
    sessionInfoOpen: true,
    selectedSession: {
      ...session,
      webUis: [
        {
          name: 'Design editor',
          url: '/design/sample/',
        },
      ],
    },
  },
  decorators: [
    (Story) => (
      <div style={{ width: '620px', height: '800px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
  // An ended session replaces the composer once `/actions` answers, which would
  // leave the narrow composer out of the overflow check.
  parameters: { msw: { handlers: { actions: actionsHandler(true) } } },
}

export const DoneSessionCanBeClosed: Story = {
  name: 'A Done session exposes Close in its conversation header',
  args: {
    selectedSession: { ...session, category: 'done', kind: null },
  },
}

export const IPhoneShowsTheInboxBeforeSelection: Story = {
  name: 'The iPhone shows the inbox before a conversation is selected',
  args: {
    inboxProps: { ...inboxProps, selectedId: null },
    selectedSession: null,
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{ width: '390px', height: '844px', display: 'flex' }}
      >
        <Story />
      </div>
    ),
  ],
}

export const ConversationTakesTheFullWidth: Story = {
  name: 'The conversation takes the full width without the inbox list',
  args: { inboxHidden: true },
}

export const FullWidthConversationShowsAnError: Story = {
  name: 'A full-width conversation shows the error above it',
  args: {
    inboxHidden: true,
    inboxProps: { ...inboxProps, error: 'The session feed disconnected.' },
  },
}

export const DesktopShowsTheInboxBeforeSelection: Story = {
  name: 'The desktop shows the inbox before a conversation is selected',
  args: {
    inboxProps: { ...inboxProps, selectedId: null },
    selectedSession: null,
  },
}
