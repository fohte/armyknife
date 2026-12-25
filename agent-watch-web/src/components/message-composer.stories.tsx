import '#components/conversation-keyboard.css'
import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'
import '#components/session-view-panel-stack.css'

import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import type { SessionUsage } from '#agent-usage'
import { MessageComposer } from '#components/message-composer'
import { SessionUsageRow } from '#components/session-usage-row'

const mobileUsage: SessionUsage = {
  sessionId: 'example-mobile-session',
  engine: 'claude',
  model: 'Example Model C',
  effort: 'medium',
  context: {
    usedTokens: 18_765,
    windowTokens: 200_000,
    usedPercentage: 9,
  },
  rateLimits: {
    fiveHour: {
      usedPercentage: 31,
      resetsAt: 1_900_100_000,
      windowSeconds: 18_000,
    },
    sevenDay: {
      usedPercentage: 62,
      resetsAt: 1_900_600_000,
      windowSeconds: 604_800,
    },
  },
  version: '0.3.0',
  observedAt: '2030-01-02T00:00:00Z',
}

const meta = {
  component: MessageComposer,
  args: {
    draft: '',
    placeholder: 'Message session',
    disabled: false,
    isSending: false,
    isProcessingAttachments: false,
    isMobile: false,
    canInterrupt: false,
    attachments: [],
    onDraftChange: () => undefined,
    onKeyDown: () => undefined,
    onPasteFiles: () => undefined,
    onRemoveAttachment: () => undefined,
    onSend: () => undefined,
    onInterrupt: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ height: '800px', display: 'flex', alignItems: 'end' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof MessageComposer>

export default meta
type Story = StoryObj<typeof meta>
const mobileViewportDecorator: Decorator = (Story) => (
  <div
    style={{
      width: 'min(390px, 100%)',
      height: '844px',
      display: 'flex',
      flexDirection: 'column',
      justifyContent: 'flex-end',
      background: '#0a0a0a',
    }}
  >
    <Story />
    <SessionUsageRow isMobile usage={mobileUsage} />
  </div>
)

export const EmptyComposer: Story = {
  name: 'The composer is ready for a new message',
}

export const ComposerWithDraft: Story = {
  name: 'The composer expands to show a longer draft',
  args: {
    draft:
      'Add bounded retries to the request client. Keep the original error when all attempts fail, and make the delay grow between attempts.',
  },
}

export const ComposerWithSkillSuggestions: Story = {
  name: 'The composer filters skills after the slash trigger',
  args: {
    draft: '/deb',
    engine: 'claude',
    skills: [
      { name: 'design-flow', description: 'Help shape a design.' },
      { name: 'debug-flow', description: 'Investigate and fix errors.' },
    ],
  },
}

export const ComposerWithImageAttachment: Story = {
  name: 'The composer shows a pasted image before sending',
  args: {
    attachments: [
      {
        id: 'image-1',
        name: 'screenshot.gif',
        size: 1024,
        previewUrl:
          'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs=',
      },
    ],
  },
}

export const ComposerWithDocumentAttachment: Story = {
  name: 'The composer shows a document name and size before sending',
  args: {
    attachments: [
      {
        id: 'document-1',
        name: 'design-mock.html',
        size: 12 * 1024 * 1024,
        previewUrl: null,
      },
    ],
  },
}

export const MobileComposer: Story = {
  name: 'The mobile composer places send and interrupt beside the text field',
  args: {
    isMobile: true,
    canInterrupt: true,
  },
  decorators: [mobileViewportDecorator],
}

export const MobileComposerWithoutInterrupt: Story = {
  name: 'The mobile composer sends without an interrupt control',
  args: {
    isMobile: true,
  },
  decorators: [mobileViewportDecorator],
}

export const MobileComposerWithAttachment: Story = {
  name: 'The mobile composer shows an attachment without an interrupt control',
  args: {
    isMobile: true,
    attachments: [
      {
        id: 'example-attachment',
        name: 'example-notes.txt',
        size: 1024,
        previewUrl: null,
      },
    ],
  },
  decorators: [mobileViewportDecorator],
}

export const MobileComposerWithAttachmentAndInterrupt: Story = {
  name: 'The mobile composer shows an attachment below the text and action controls',
  args: {
    isMobile: true,
    canInterrupt: true,
    attachments: [
      {
        id: 'example-attachment',
        name: 'example-notes.txt',
        size: 1024,
        previewUrl: null,
      },
    ],
  },
  decorators: [mobileViewportDecorator],
}

export const InterruptRequestIsSending: Story = {
  name: 'The interrupt control shows progress while its request is sending',
  args: {
    canInterrupt: true,
    isInterrupting: true,
  },
}

// The conversation screen in the height left above the phone keyboard.
const replyTypedDecorator: Decorator = (Story) => (
  <section
    className="conversation-pane"
    data-mobile="true"
    data-keyboard="reply"
    style={{ width: 'min(390px, 100%)', height: '508px', flex: 'none' }}
  >
    <div className="conversation-pane-body">
      <div className="conversation-timeline-area" />
      <Story />
    </div>
  </section>
)

const typedImage = {
  id: 'typed-image',
  name: 'sample.gif',
  size: 1024,
  previewUrl: 'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs=',
}

export const MobileReplyGrowsWithItsText: Story = {
  name: 'The iPhone reply grows to show an image and five typed lines',
  args: {
    isMobile: true,
    attachments: [typedImage],
    draft: Array.from(
      { length: 5 },
      (_, index) => `Sample line ${String(index + 1)}`,
    ).join('\n'),
  },
  decorators: [replyTypedDecorator],
}

export const MobileReplyScrollsInside: Story = {
  name: 'The iPhone reply fills the screen and scrolls a longer text inside',
  args: {
    isMobile: true,
    attachments: [typedImage],
    draft: Array.from(
      { length: 40 },
      (_, index) => `Sample line ${String(index + 1)}`,
    ).join('\n'),
  },
  decorators: [replyTypedDecorator],
}

export const WhenIdleButtonWhileTheSessionWorks: Story = {
  name: 'The composer offers to send the draft when the session is idle',
  args: {
    draft: 'Update the example notes when you are done.',
    onSendWhenIdle: () => undefined,
  },
}

export const WhenIdleButtonIsDisabled: Story = {
  name: 'The send when idle button is dimmed while the draft is empty',
  args: {
    onSendWhenIdle: () => undefined,
  },
}

export const MobileWhenIdleButton: Story = {
  name: 'The iPhone composer puts When idle between interrupt and send',
  args: {
    isMobile: true,
    canInterrupt: true,
    draft: 'Update the example notes when you are done.',
    onSendWhenIdle: () => undefined,
  },
  decorators: [mobileViewportDecorator],
}

export const MobileWhenIdleButtonIsDisabled: Story = {
  name: 'The iPhone When idle button is dimmed while the draft is empty',
  args: {
    isMobile: true,
    canInterrupt: true,
    onSendWhenIdle: () => undefined,
  },
  decorators: [mobileViewportDecorator],
}

export const MobileReplyRowIsEmpty: Story = {
  name: 'The iPhone reply is one empty line while the keyboard is closed',
  args: {
    isMobile: true,
    keyboardClosed: true,
  },
  decorators: [mobileViewportDecorator],
}

export const MobileReplyRowCutsALongDraft: Story = {
  name: 'The one-line iPhone reply cuts a long draft with an ellipsis',
  args: {
    isMobile: true,
    keyboardClosed: true,
    draft:
      'Add bounded retries to the request client.\nKeep the original error when all attempts fail.',
  },
  decorators: [mobileViewportDecorator],
}

export const MobileReplyRowWhileATurnRuns: Story = {
  name: 'The one-line iPhone reply offers only Interrupt while a turn runs',
  args: {
    isMobile: true,
    keyboardClosed: true,
    canInterrupt: true,
    draft: 'Update the example notes when you are done.',
    onSendWhenIdle: () => undefined,
  },
  decorators: [mobileViewportDecorator],
}

export const MobileReplyWithAnImageStaysTall: Story = {
  name: 'The iPhone reply stays tall with an image while the keyboard is closed',
  args: {
    isMobile: true,
    keyboardClosed: true,
    attachments: [typedImage],
  },
  decorators: [mobileViewportDecorator],
}
