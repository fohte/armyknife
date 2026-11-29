import type { Meta, StoryObj } from '@storybook/react-vite'

import { UserWithContent } from '#components/user-with-content'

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
          source:
            'data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%221200%22 height=%22900%22%3E%3Crect width=%221200%22 height=%22900%22 fill=%22%23dbeafe%22/%3E%3C/svg%3E',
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
  name: 'The user message toolbar offers link and text copying',
  args: {
    message: {
      type: 'user',
      id: 'message-fixture',
      text: 'Please inspect the example output.',
    },
    sessionId: 'session-fixture',
    messageActionsOpen: true,
  },
}

export const PhoneUserMessageActionsAreVisible: Story = {
  name: 'The phone user message sheet offers link and text copying',
  args: {
    isMobile: true,
    message: {
      type: 'user',
      id: 'message-fixture',
      text: 'Please inspect the example output.',
    },
    sessionId: 'session-fixture',
    messageActionsOpen: true,
  },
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

stdout:
\`\`\`text
(empty)
\`\`\`

stderr:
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

export const QueuedPromptUsesUserMessageStyling: Story = {
  name: 'A queued prompt uses the You message styling',
  args: {
    message: {
      type: 'queued_user',
      content: [{ type: 'text', text: 'Please rerun the fixture check.' }],
    },
  },
}

export const QueuedPromptShowsItsImage: Story = {
  name: 'A queued prompt shows its image attachment at full brightness',
  args: {
    message: {
      type: 'queued_user',
      content: [
        { type: 'text', text: 'Inspect this screenshot: ' },
        {
          type: 'image',
          source: 'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs=',
          available: true,
        },
      ],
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
