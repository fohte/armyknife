import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationPaneFooter } from '#components/conversation-pane-footer'
import { sampleTodo } from '#components/pending-cards-fixtures.test'
import type { Session, SessionActions } from '#types'

const session: Session = {
  id: 'sample-session',
  engine: 'claude',
  category: 'needs_action',
  isPaused: false,
  kind: 'Message',
  title: 'Add request retry handling',
  preview: null,
  elapsedSeconds: 18,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const meta = {
  component: ConversationPaneFooter,
  args: {
    viewProps: {
      session,
      messages: [],
      loading: false,
      error: null,
      actions,
      onAction: () => Promise.resolve(true),
      onSelectSession: () => undefined,
    },
    keyboard: null,
    mergeBandRef: () => undefined,
    lifecycleBand: null,
    subscribeHide: () => () => undefined,
    onPendingCardsOpenChange: () => undefined,
    onSelectSession: () => undefined,
    isEnded: false,
    statusBandState: null,
    activeTool: undefined,
    onReturnToCard: () => undefined,
    storageAvailable: true,
    composerProps: {
      draft: '',
      actionsSettled: true,
      engine: 'claude',
      skills: [],
      disabled: false,
      isSending: false,
      isProcessingAttachments: false,
      isMobile: false,
      canInterrupt: false,
      isInterrupting: false,
      attachments: [],
      onDraftChange: () => undefined,
      onKeyDown: () => undefined,
      onPasteFiles: () => undefined,
      onRemoveAttachment: () => undefined,
      onSend: () => undefined,
      onInterrupt: () => undefined,
      restoreSignal: 0,
    },
    focusDraft: null,
    displayedError: null,
  },
  decorators: [
    (Story, { args }) => (
      <section
        className={
          args.viewProps.isMobile === true
            ? 'conversation-pane story-mobile-layout'
            : 'conversation-pane'
        }
        data-layout={args.viewProps.isMobile === true ? 'mobile' : 'desktop'}
        style={args.viewProps.isMobile === true ? { width: 390 } : undefined}
      >
        <div className="conversation-pane-body">
          <Story />
        </div>
      </section>
    ),
  ],
} satisfies Meta<typeof ConversationPaneFooter>

export default meta
type Story = StoryObj<typeof meta>

export const Replying: Story = {
  name: 'The reply box sits below a running session',
}

export const StorageUnavailable: Story = {
  name: 'A notice above the reply box says drafts may be lost',
  args: { storageAvailable: false },
}

export const Failed: Story = {
  name: 'An error shows below the reply box',
  args: { displayedError: 'Could not send the message.' },
}

const phoneRunningArgs = {
  viewProps: {
    ...meta.args.viewProps,
    isMobile: true,
    pendingDescendantCards: [sampleTodo(session, 1)],
  },
  statusBandState: { kind: 'working' as const, detail: null },
  composerProps: {
    ...meta.args.composerProps,
    isMobile: true,
    canInterrupt: true,
  },
}

export const PhoneWaitingWhileRunning: Story = {
  name: 'The phone says on the waiting line how long the turn has run',
  args: phoneRunningArgs,
}

export const PhoneWaitingWithBackgroundTask: Story = {
  name: 'The phone keeps the Working band while a background task runs',
  args: {
    ...phoneRunningArgs,
    viewProps: {
      ...phoneRunningArgs.viewProps,
      backgroundTasks: [
        {
          id: 'sample-task',
          kind: 'background_task',
          description: 'Watch the sample build',
          elapsedSeconds: 5,
        },
      ],
    },
  },
}
