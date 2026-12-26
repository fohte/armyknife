import type { Meta, StoryObj } from '@storybook/react-vite'

import { UserWithContent } from '#components/user-with-content'

const largeImageSource =
  'data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%221200%22 height=%22900%22%3E%3Crect width=%221200%22 height=%22900%22 fill=%22%23dbeafe%22/%3E%3C/svg%3E'

const meta = {
  component: UserWithContent,
  args: {
    message: {
      type: 'user_with_content',
      content: [
        { type: 'text', text: 'Please inspect this screenshot: ' },
        {
          type: 'image',
          source: 'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs=',
          available: true,
        },
        { type: 'text', text: ' and retry the check.' },
      ],
      from: 'Example session',
    },
  },
} satisfies Meta<typeof UserWithContent>

export default meta
type Story = StoryObj<typeof meta>

export const ImageAppearsBetweenUserText: Story = {
  name: 'The user message shows an image between its text',
}

export const FirstMessageShowsBoundedImage: Story = {
  name: 'The first message shows a large attached image as a bounded thumbnail below its text',
  args: {
    message: {
      type: 'user_with_content',
      content: [
        { type: 'text', text: 'Inspect this screenshot.' },
        {
          type: 'image',
          source: largeImageSource,
          available: true,
        },
      ],
    },
  },
}

export const ExpiredImageIsExplained: Story = {
  name: 'The user message explains that its image is no longer available',
  args: {
    message: {
      type: 'user_with_content',
      content: [
        { type: 'text', text: 'Please inspect this screenshot.' },
        {
          type: 'image',
          source: '/api/images/00000000-0000-4000-8000-000000000001.png',
          available: false,
        },
      ],
    },
  },
}

export const TextOnlyMessageIsDisplayed: Story = {
  name: 'A text-only user message appears without image placeholders',
  args: {
    message: {
      type: 'user',
      text: 'Please rerun the example check.',
    },
  },
}

export const UserMessageActionsAreVisible: Story = {
  name: 'The user toolbar stays above a full-width first line',
  args: {
    message: {
      type: 'user',
      id: 'message-fixture',
      text: 'A fictional user message continues across the conversation column so its first line reaches the far right edge without losing any characters.',
    },
    sessionId: 'session-fixture',
    messageActionsOpen: true,
  },
}

export const PhoneUserMessageActionsAreVisible: Story = {
  name: 'The phone user message shows its copy menu after a tap',
  args: {
    isMobile: true,
    message: {
      type: 'user',
      id: 'message-fixture',
      text: 'Please inspect the example output.',
    },
    sessionId: 'session-fixture',
    messageActionsOpen: true,
    messageActionsIndex: 0,
  },
  render: (args) => (
    <div style={{ padding: '54px 10px 10px' }}>
      <UserWithContent {...args} />
    </div>
  ),
}

export const NavigationTargetIsHighlighted: Story = {
  name: "The user's message is outlined after keyboard navigation",
  args: {
    message: {
      type: 'user',
      text: 'Please rerun the example check.',
    },
    navigationHighlighted: true,
  },
}

export const CommandOutputIsHighlightedAfterShowOutput: Story = {
  name: 'The command result is outlined after Show output is selected.',
  args: {
    message: {
      type: 'user',
      timestamp: '2030-09-12T03:03:00.000Z',
      text: `Command exited with code 1 in /workspace/example.

Command:
\`\`\`text
$ printf 'sample output'
\`\`\`

Output:
\`\`\`text
(empty)
\`\`\``,
    },
    commandOutputHighlighted: true,
  },
  render: (args) => (
    <UserWithContent {...args} now={new Date('2030-09-12T03:03:00.000Z')} />
  ),
}

export const UndeliveredCommandResult: Story = {
  name: 'An undelivered command result has the resend band under its frame',
  args: {
    message: {
      type: 'queued_user',
      content: [
        {
          type: 'text',
          text: `Command exited with code 0 in ~/src/example/web-app.

Command:
\`\`\`
$ printf 'sample output'
\`\`\`

Output:
\`\`\`
sample output
\`\`\``,
        },
      ],
      queuedPromptId: 'fixture-undelivered-result',
      undelivered: true,
    },
    undelivered: {
      state: 'resend',
      messageIds: ['fixture-undelivered-result'],
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const RewindMenuShowsEngineOptions: Story = {
  name: 'The Claude user message shows all rewind options',
  args: {
    message: {
      type: 'user',
      text: 'Please rerun the example check.',
      rewindId: 'fixture-user-message',
    },
    canRewind: true,
    sessionEngine: 'claude',
    rewindMenuOpen: true,
  },
}

export const QueuedPromptHasDashedOutline: Story = {
  name: 'A queued prompt has a dashed outline and no send time',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      timestamp: '2030-09-12T03:03:00.000Z',
    },
  },
}

export const PhoneQueuedPrompt: Story = {
  name: 'A queued prompt on a phone has a dashed outline',
  args: {
    isMobile: true,
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
    },
  },
}

export const FoldedQueuedPrompt: Story = {
  name: 'A long queued prompt keeps its Show all button inside the outline',
  args: {
    message: {
      type: 'queued_user',
      content: [
        {
          type: 'text',
          text: Array.from(
            { length: 20 },
            (_, index) => `Fixture line ${String(index + 1)}`,
          ).join('\n'),
        },
      ],
    },
  },
}

export const QueuedPromptShowsItsFile: Story = {
  name: 'A queued prompt keeps its text and document name in one dashed frame',
  args: {
    message: {
      type: 'queued_user',
      content: [
        { type: 'text', text: 'Inspect this document.' },
        { type: 'file', name: 'sample-layout.html' },
      ],
    },
  },
}

export const QueuedPromptShowsItsImage: Story = {
  name: 'A queued prompt keeps its text and image in one dashed frame',
  args: {
    message: {
      type: 'queued_user',
      content: [
        { type: 'text', text: 'Inspect this screenshot: ' },
        {
          type: 'image',
          source: largeImageSource,
          available: true,
        },
      ],
    },
  },
}

export const QueuedImageOnly: Story = {
  name: 'A queued prompt with only an image has the same dashed frame',
  args: {
    message: {
      type: 'queued_user',
      content: [
        {
          type: 'image',
          source: largeImageSource,
          available: true,
        },
      ],
    },
  },
}

export const QueuedPromptExplainsUnavailableImage: Story = {
  name: 'A queued prompt explains its unavailable image inside the dashed frame',
  args: {
    message: {
      type: 'queued_user',
      content: [
        { type: 'text', text: 'Inspect this screenshot.' },
        {
          type: 'image',
          source: '/api/images/00000000-0000-4000-8000-000000000001.png',
          available: false,
        },
      ],
    },
  },
}

export const UndeliveredResend: Story = {
  name: 'An undelivered message offers resend and discard',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    undelivered: {
      state: 'resend',
      messageIds: ['fixture-undelivered-message'],
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const NoUndeliveredPrompt: Story = {
  name: 'A queued message without an undelivered marker keeps its queued label',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
    },
    undelivered: { state: 'no' },
  },
}

export const UndeliveredResumeAndResend: Story = {
  name: 'An ended session offers resume and resend together',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    undelivered: {
      state: 'resumeResend',
      messageIds: ['fixture-undelivered-message'],
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const UndeliveredSessionCannotResume: Story = {
  name: 'An ended session without resume capability keeps discard available',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    undelivered: {
      state: 'resumeResend',
      canResume: false,
      messageIds: ['fixture-undelivered-message'],
      onDiscard: () => undefined,
    },
  },
}

export const UndeliveredResending: Story = {
  name: 'An undelivered message shows that resend is in progress',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    undelivered: { state: 'resending' },
  },
}

export const EarlierUndeliveredMessageIsGrouped: Story = {
  name: 'An earlier undelivered message leaves actions under the final message',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    undelivered: { state: 'grouped', count: 2 },
  },
}

export const UndeliveredGroupResend: Story = {
  name: 'The final undelivered message offers actions for two messages',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-last-message-id',
      undelivered: true,
    },
    undelivered: {
      state: 'resumeResend',
      count: 2,
      messageIds: ['fixture-first-message-id', 'fixture-last-message-id'],
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const UndeliveredError: Story = {
  name: 'An undelivered message shows its resend error',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    undelivered: {
      state: 'resend',
      messageIds: ['fixture-undelivered-message'],
      error: 'The attachment is unavailable.',
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const UndeliveredPhoneError: Story = {
  name: 'The phone message shows its resend error between the text and the actions',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    isMobile: true,
    undelivered: {
      state: 'resend',
      messageIds: ['fixture-undelivered-message'],
      error: 'The attachment is unavailable.',
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const UndeliveredGroupResendStopped: Story = {
  name: 'A grouped resend shows how many messages were not sent',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-last-message-id',
      undelivered: true,
    },
    undelivered: {
      state: 'resend',
      count: 3,
      messageIds: [
        'fixture-first-message-id',
        'fixture-middle-message-id',
        'fixture-last-message-id',
      ],
      error:
        'Resend stopped at message 2 of 3; 2 messages were not sent: The attachment is unavailable.',
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const UndeliveredPhoneActions: Story = {
  name: 'The phone message gives resend and discard 44 pixel targets',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    isMobile: true,
    undelivered: {
      state: 'resumeResend',
      messageIds: ['fixture-undelivered-message'],
      onResend: () => undefined,
      onDiscard: () => undefined,
    },
  },
}

export const UndeliveredPhoneDiscardOnly: Story = {
  name: 'A phone message keeps one discard action full width',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
      queuedPromptId: 'fixture-undelivered-message',
      undelivered: true,
    },
    isMobile: true,
    undelivered: {
      state: 'resumeResend',
      canResume: false,
      messageIds: ['fixture-undelivered-message'],
      onDiscard: () => undefined,
    },
  },
}

export const NonImageAttachmentNameAppears: Story = {
  name: 'The user message shows the name of a document attachment',
  args: {
    message: {
      type: 'user_with_content',
      content: [
        { type: 'text', text: 'Inspect this document.' },
        { type: 'file', name: 'sample-layout.html' },
      ],
    },
  },
}

export const PreviousDayUserMessageShowsItsDate: Story = {
  name: 'A user message shows its date when it was sent the previous day',
  args: {
    message: {
      type: 'user',
      text: 'Please review the fictional changes.',
      timestamp: new Date(2030, 8, 11, 18, 58).toISOString(),
    },
  },
  render: (args) => (
    <UserWithContent {...args} now={new Date(2030, 8, 12, 12)} />
  ),
}

const waitingMessage = {
  type: 'queued_user' as const,
  queuedPromptId: 'held-fixture',
  whenIdle: true,
  content: [
    { type: 'text' as const, text: 'Update the example notes afterwards.' },
  ],
}

const waitingMessageWithAttachments = {
  ...waitingMessage,
  content: [
    ...waitingMessage.content,
    { type: 'image' as const, source: largeImageSource, available: true },
    { type: 'file' as const, name: 'example-notes.txt' },
  ],
}

const held = {
  busy: false,
  onSendNow: () => undefined,
  onCancel: () => undefined,
}

export const MessageWaitsForIdle: Story = {
  name: 'A message waiting for idle offers Send now and Cancel',
  args: { message: waitingMessage, held },
}

export const MessageWithAttachmentsWaitsForIdle: Story = {
  name: 'A message waiting for idle keeps its image and file in the frame',
  args: { message: waitingMessageWithAttachments, held },
}

export const WaitingMessageButtonsAreDisabled: Story = {
  name: 'The buttons of a waiting message are disabled while one of them runs',
  args: { message: waitingMessage, held: { ...held, busy: true } },
}

const unsentMessage = { ...waitingMessage, turnFailed: true }

export const MessageIsNotSentAfterAFailedTurn: Story = {
  name: 'A message kept after a failed turn says when it is sent',
  args: { message: unsentMessage, held: { ...held, unsentCount: 1 } },
}

export const LastOfMessagesNotSentAfterAFailedTurn: Story = {
  name: 'The last of two messages kept after a failed turn says both are sent',
  args: { message: unsentMessage, held: { ...held, unsentCount: 2 } },
}

export const PhoneMessageIsNotSentAfterAFailedTurn: Story = {
  name: 'An iPhone message kept after a failed turn says when it is sent',
  args: {
    message: unsentMessage,
    held: { ...held, unsentCount: 1 },
    isMobile: true,
  },
}

export const PhoneMessageWaitsForIdle: Story = {
  name: 'An iPhone message waiting for idle has tall Send now and Cancel',
  args: { message: waitingMessage, held, isMobile: true },
}

export const PhoneMessageWithAttachmentsWaitsForIdle: Story = {
  name: 'An iPhone message waiting for idle keeps its attachments in the frame',
  args: { message: waitingMessageWithAttachments, held, isMobile: true },
}

export const PhoneWaitingMessageButtonsAreDisabled: Story = {
  name: 'The buttons of a waiting iPhone message are disabled',
  args: {
    message: waitingMessage,
    held: { ...held, busy: true },
    isMobile: true,
  },
}

const queuedMessage = {
  type: 'queued_user' as const,
  queuedPromptId: 'queued-fixture',
  content: waitingMessage.content,
}

const queuedMessageWithAttachments = {
  ...queuedMessage,
  content: waitingMessageWithAttachments.content,
}

const lastOfTwo = { ...held, sendLabel: 'Send all 2 now' }

const cancelOnly = { busy: false, onCancel: () => undefined }

const sendOnly = { busy: false, onSendNow: () => undefined }

const sendAllOnly = { ...sendOnly, sendLabel: 'Send all 2 now' }

export const OnlyQueuedMessage: Story = {
  name: 'The only queued message offers Send now and Cancel',
  args: { message: queuedMessage, held },
}

export const LastOfQueuedMessages: Story = {
  name: 'The last of two queued messages offers to send both, with attachments',
  args: { message: queuedMessageWithAttachments, held: lastOfTwo },
}

export const EarlierQueuedMessage: Story = {
  name: 'An earlier queued message offers only Cancel',
  args: { message: queuedMessage, held: cancelOnly },
}

export const OnlyQueuedCodexMessage: Story = {
  name: 'The only queued Codex message offers only Send now',
  args: { message: queuedMessage, held: sendOnly },
}

export const LastOfQueuedCodexMessages: Story = {
  name: 'The last of two queued Codex messages offers only to send both',
  args: { message: queuedMessage, held: sendAllOnly },
}

export const EarlierQueuedCodexMessage: Story = {
  name: 'An earlier queued Codex message has no buttons in its name row',
  args: { message: queuedMessage },
}

export const QueuedMessageButtonsAreDisabled: Story = {
  name: 'The buttons of a queued message are disabled while an action runs',
  args: { message: queuedMessage, held: { ...lastOfTwo, busy: true } },
}

export const PhoneOnlyQueuedMessage: Story = {
  name: 'The only queued iPhone message offers Send now and Cancel',
  args: { message: queuedMessage, held, isMobile: true },
}

export const PhoneLastOfQueuedMessages: Story = {
  name: 'The last of two queued iPhone messages offers to send both',
  args: {
    message: queuedMessageWithAttachments,
    held: lastOfTwo,
    isMobile: true,
  },
}

export const PhoneEarlierQueuedMessage: Story = {
  name: 'An earlier queued iPhone message offers only Cancel',
  args: { message: queuedMessage, held: cancelOnly, isMobile: true },
}

export const PhoneOnlyQueuedCodexMessage: Story = {
  name: 'The only queued Codex message on an iPhone offers only Send now',
  args: { message: queuedMessage, held: sendOnly, isMobile: true },
}

export const PhoneLastOfQueuedCodexMessages: Story = {
  name: 'The last of two queued Codex messages on an iPhone only sends both',
  args: { message: queuedMessage, held: sendAllOnly, isMobile: true },
}

export const PhoneEarlierQueuedCodexMessage: Story = {
  name: 'An earlier queued Codex message on an iPhone has no buttons',
  args: { message: queuedMessage, isMobile: true },
}

export const PhoneQueuedMessageButtonsAreDisabled: Story = {
  name: 'The buttons of a queued iPhone message are disabled',
  args: {
    message: queuedMessage,
    held: { ...lastOfTwo, busy: true },
    isMobile: true,
  },
}
