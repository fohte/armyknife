import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationLifecycleBand } from '#components/conversation-lifecycle-band'
import { InboxItemMergeView } from '#components/inbox-item-merge-view'
import {
  InboxItemPaneView,
  type InboxItemPaneViewProps,
} from '#components/inbox-item-pane-view'
import { MessageComposer } from '#components/message-composer'
import type { InboxItem } from '#inbox-items'
import type { ChatItem, SessionActions, WaitingItem } from '#types'

const since = new Date(Date.now() - 240_000).toISOString()

function item(waiting: Omit<WaitingItem, 'since'>): InboxItem {
  return {
    key: 'sample-item',
    session: {
      id: 'sample-session',
      category: 'needs_action',
      isPaused: false,
      kind: waiting.kind,
      title: 'Rework the notification resend',
      preview: null,
      elapsedSeconds: 240,
      unread: false,
      task: null,
      repo: 'example/service',
      project: 'sample project',
      parent: null,
      ancestorSessionIds: [],
      pullRequest: null,
    },
    waiting: { since, ...waiting },
  }
}

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: false,
  openInTerminal: true,
  rewind: false,
}

const latestReply: InboxItemPaneViewProps['content']['latestReply'] = {
  message: {
    type: 'assistant',
    text: 'The resend now stops after a fixed number of attempts.\n\n- Added a test for the last attempt\n- Left the delay unchanged',
  },
}

function withCard(message: ChatItem): InboxItemPaneViewProps['content'] {
  return { card: { message }, latestReply }
}

const replyOnly = { card: null, latestReply }

const meta = {
  component: InboxItemPaneView,
  args: {
    item: item({
      kind: 'Question',
      requestId: 'sample-request',
      title: 'Should retries stop after three attempts?',
    }),
    position: { number: 1, total: 4 },
    onNext: () => undefined,
    onOpenConversation: () => undefined,
    onOpenReview: () => undefined,
    content: withCard({
      type: 'question',
      requestId: 'sample-request',
      questions: [
        {
          header: 'Retries',
          question: 'Should retries stop after three attempts?',
          choices: [
            { label: 'Stop after three' },
            { label: 'Keep retrying', description: 'With a longer delay.' },
          ],
          multi_select: false,
          answer: null,
        },
      ],
    }),
    cardProps: {
      actions,
      actionsReady: true,
      openInTerminalStatus: null,
      onAction: () => Promise.resolve(true),
      onOpenInTerminal: () => undefined,
      onSelectSession: () => undefined,
    },
    footer: (
      <MessageComposer
        draft=""
        placeholder="Reply to this session"
        disabled={false}
        isSending={false}
        isProcessingAttachments={false}
        isMobile={false}
        canInterrupt={false}
        attachments={[]}
        onDraftChange={() => undefined}
        onKeyDown={() => undefined}
        onPasteFiles={() => undefined}
        onRemoveAttachment={() => undefined}
        onSend={() => undefined}
        onInterrupt={() => undefined}
      />
    ),
  },
  decorators: [
    (Story) => (
      <div style={{ display: 'flex', width: 800, height: 800 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxItemPaneView>

export default meta
type Story = StoryObj<typeof meta>

export const Question: Story = {
  name: 'A question shows its choices without repeating the title',
}

export const Approve: Story = {
  name: 'A permission request shows its command and the answer buttons',
  args: {
    item: item({
      kind: 'Approve',
      requestId: 'sample-request',
      tool: 'Bash',
      title: 'Bash: printf done',
    }),
    content: withCard({
      type: 'permission',
      requestId: 'sample-request',
      tool: 'Bash',
      description: '',
      command: "printf '%s\\n' done",
    }),
  },
}

export const ErrorItem: Story = {
  name: 'An error shows the latest reply before the conversation link',
  args: {
    item: item({ kind: 'Error', title: 'Tests exited with code 101' }),
    content: replyOnly,
  },
}

export const Proposal: Story = {
  name: 'A proposal shows its options',
  args: {
    item: item({
      kind: 'Proposal',
      seq: 1,
      title: 'When should the new setting take effect?',
    }),
    content: withCard({
      type: 'proposal',
      seq: 1,
      title: 'When should the new setting take effect?',
      summary: 'Choose how the setting should be introduced.',
      options: [
        {
          label: 'On the next start',
          description: 'Apply it when the session starts again.',
          pros: ['No interruption'],
          cons: ['Takes effect later'],
          recommended: true,
        },
        {
          label: 'Immediately',
          description: 'Apply it to the running session.',
          pros: ['Takes effect at once'],
          cons: ['Restarts the current step'],
          recommended: false,
        },
      ],
      answer: null,
      resolved: false,
      resolution: null,
      comment: null,
    }),
  },
}

export const CritReview: Story = {
  name: 'A crit review opens with one button',
  args: {
    item: item({ kind: 'Review', title: 'Review the resend limit' }),
    content: replyOnly,
  },
}

export const DraftReview: Story = {
  name: 'A draft under review offers to open the drafts',
  args: {
    item: item({
      kind: 'Review',
      title: 'Review the pull request draft',
      document: {
        id: 'sample-document',
        kind: 'pr_draft',
        target: { repository: 'example/service' },
      },
    }),
    content: replyOnly,
  },
}

export const Todo: Story = {
  name: 'A to-do shows what to do and its buttons',
  args: {
    item: item({
      kind: 'Todo',
      seq: 2,
      title: 'Check the delivery log on the staging server',
    }),
    content: withCard({
      type: 'todo',
      seq: 2,
      title: 'Check the delivery log on the staging server',
      detail: 'Send one notification and confirm that it appears once.',
      completed: false,
      resolution: null,
      comment: null,
    }),
  },
}

const pullRequest = {
  number: 12,
  state: 'Open',
  owner: 'example',
  repo: 'service',
  title: 'Limit the retries',
  headSha: 'sample-head',
  ciState: 'Successful',
} as const

function mergeStory(isMobile: boolean): NonNullable<Story['args']> {
  return {
    item: {
      ...item({ kind: 'Merge', title: 'PR #12 Limit the retries' }),
      pullRequest,
    },
    content: replyOnly,
    merge: (
      <InboxItemMergeView
        pullRequest={pullRequest}
        isMobile={isMobile}
        onMerge={() => undefined}
        onRetry={() => undefined}
      />
    ),
  }
}

export const Merge: Story = {
  name: 'A pull request to merge shows its checks, the button, and two links',
  args: mergeStory(false),
}

export const Loading: Story = {
  name: 'While loading, the title stands above the loading message',
  args: { content: { card: null, latestReply: null }, loading: true },
}

export const LeftTheList: Story = {
  name: 'An item that left the list is shown without its number',
  args: { position: null },
}

export const Settled: Story = {
  name: 'A settled proposal fades, marks the chosen option, and says how it ended',
  args: {
    ...Proposal.args,
    position: null,
    settled: {
      kind: 'Proposal',
      word: 'answered',
      at: '2020-01-01T10:20:00',
      detail: 'Immediately',
      card: { choice: 1, answers: null },
    },
  },
}

function phoneComposer(draft: string) {
  return (
    <MessageComposer
      draft={draft}
      placeholder="Reply to this session"
      disabled={false}
      isSending={false}
      isProcessingAttachments={false}
      isMobile
      canInterrupt={false}
      attachments={[]}
      onDraftChange={() => undefined}
      onKeyDown={() => undefined}
      onPasteFiles={() => undefined}
      onRemoveAttachment={() => undefined}
      onSend={() => undefined}
      onInterrupt={() => undefined}
    />
  )
}

const onPhone: Story['args'] = {
  onBack: () => undefined,
  footer: phoneComposer(''),
}

function restartBand(isMobile: boolean) {
  return (
    <ConversationLifecycleBand
      endedAt={undefined}
      startup={undefined}
      startupAt={undefined}
      startKind="resumed"
      isEnded={false}
      restartWhenIdle
      isResuming={false}
      canResume={false}
      isMobile={isMobile}
      canOpenInTerminal
      paneVisible={false}
      pane={null}
      onResume={() => undefined}
      onCancelRestart={() => undefined}
      onTogglePane={() => undefined}
      onOpenInTerminal={() => undefined}
      onRetry={() => undefined}
      onClose={() => undefined}
    />
  )
}

export const RestartPending: Story = {
  name: 'A pending restart stands above the reply box and its divider',
  args: { ...CritReview.args, restartBand: restartBand(false) },
}

// Inside the app shell, whose button styles the phone sizes have to beat.
function phoneFrame(height: number): NonNullable<Story['decorators']> {
  return [
    (Story) => (
      <div
        className="agent-watch-shell story-mobile-layout"
        data-layout="mobile"
        data-mobile-screen="item"
        style={{ width: 390, height }}
      >
        <Story />
      </div>
    ),
  ]
}

const phoneDecorators = phoneFrame(800)
// The height left above the keyboard.
const typingDecorators = phoneFrame(508)

const typedReply = 'Also send it to the person on call at night.'

export const PhoneQuestion: Story = {
  name: 'On a phone, a question has a back button above tall choices',
  args: onPhone,
  decorators: phoneDecorators,
}

export const PhoneApprove: Story = {
  name: 'On a phone, a permission request has tall answer buttons',
  args: { ...Approve.args, ...onPhone },
  decorators: phoneDecorators,
}

export const PhoneError: Story = {
  name: 'On a phone, an error shows the latest reply above the reply box',
  args: { ...ErrorItem.args, ...onPhone },
  decorators: phoneDecorators,
}

export const PhoneProposal: Story = {
  name: 'On a phone, a proposal stretches its buttons across the screen',
  args: { ...Proposal.args, ...onPhone },
  decorators: phoneDecorators,
}

export const PhoneTodo: Story = {
  name: 'On a phone, a to-do stretches its buttons across the screen',
  args: { ...Todo.args, ...onPhone },
  decorators: phoneDecorators,
}

export const PhoneReview: Story = {
  name: 'On a phone, a review has one full-width button',
  args: { ...CritReview.args, ...onPhone },
  decorators: phoneDecorators,
}

export const PhoneMerge: Story = {
  name: 'On a phone, a pull request to merge has a tall button and links',
  args: { ...mergeStory(true), ...onPhone },
  decorators: phoneDecorators,
}

export const PhoneSettled: Story = {
  name: 'On a phone, a settled proposal has a tall Next item button',
  args: { ...Settled.args, ...onPhone },
  decorators: phoneDecorators,
}

export const PhoneRestartPending: Story = {
  name: 'On a phone, a pending restart spans the screen above the reply box',
  args: { ...CritReview.args, ...onPhone, restartBand: restartBand(true) },
  decorators: phoneDecorators,
}

export const PhoneReplying: Story = {
  name: 'On a phone, only the item and the reply stay while the reply is typed',
  args: {
    ...Proposal.args,
    ...onPhone,
    footer: phoneComposer(typedReply),
    restartBand: restartBand(true),
    defaultTypingIn: 'reply',
  },
  decorators: typingDecorators,
}

export const PhoneSettledWhileReplying: Story = {
  name: 'On a phone, an item settled while the reply is typed keeps its result and Next item',
  args: {
    ...Settled.args,
    ...onPhone,
    footer: phoneComposer(typedReply),
    defaultTypingIn: 'reply',
  },
  decorators: typingDecorators,
}

export const PhoneCommenting: Story = {
  name: 'On a phone, a comment of a card is typed without the reply box',
  args: { ...Todo.args, ...onPhone, defaultTypingIn: 'card' },
  decorators: typingDecorators,
}
