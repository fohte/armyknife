import type { Meta, StoryObj } from '@storybook/react-vite'

import { HighlightedText } from '#components/highlighted-text'

const meta = {
  component: HighlightedText,
} satisfies Meta<typeof HighlightedText>

export default meta
type Story = StoryObj<typeof meta>

export const Matches: Story = {
  name: 'Matched characters get a gray background',
  args: {
    marked: {
      text: 'Fold a paper boat from paper',
      ranges: [
        [7, 12],
        [23, 28],
      ],
    },
  },
}

export const NoMatch: Story = {
  name: 'Text without a match stays as it is',
  args: { marked: { text: 'Fold a paper boat', ranges: [] } },
}
