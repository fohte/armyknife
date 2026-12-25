import '#components/user-with-content.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { FoldedUserText } from '#components/folded-user-text'
import { MarkdownMessage } from '#components/markdown-message'

const longText = [
  'Please fix how the sample notification is resent.',
  '',
  'Current behavior',
  '- A failed request is sent again after 5 seconds',
  '- It never stops',
  '',
  'Expected behavior',
  '- The delay doubles each time',
  '- It stops after a limit',
  '- A 4xx response is not resent',
  '- The reason it stopped is shown',
  '',
  'List the files you changed when you are done.',
].join('\n')

function message(text: string) {
  return <MarkdownMessage className="chat-user-message">{text}</MarkdownMessage>
}

const meta = {
  component: FoldedUserText,
  args: { children: message(longText) },
  decorators: [
    (Story) => (
      <div className="chat-user-group">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof FoldedUserText>

export default meta
type Story = StoryObj<typeof meta>

export const LongMessageIsFolded: Story = {
  name: 'A long message shows its start and a button that counts all its lines',
}

export const LongMessageIsOpen: Story = {
  name: 'An opened long message shows everything and a button to fold it',
  args: { defaultOpen: true },
}

export const ShortMessageHasNoButton: Story = {
  name: 'A short message has no button under it',
  args: { children: message('Please rerun the example check.') },
}
