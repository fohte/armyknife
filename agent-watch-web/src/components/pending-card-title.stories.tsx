import type { Meta, StoryObj } from '@storybook/react-vite'

import { PendingTitle } from '#components/pending-card-title'
import {
  TitleReferences,
  titleWithReferences,
} from '#components/title-reference-fixtures.test'

const meta = {
  component: PendingTitle,
  decorators: [
    (Story) => (
      <TitleReferences>
        <Story />
      </TitleReferences>
    ),
  ],
  args: {
    item: {
      kind: 'card',
      key: 'sample-parent:todo:1',
      waitingSince: 0,
      card: {
        sessionId: 'sample-parent',
        sessionTitle: 'Review sample work',
        own: true,
        item: {
          type: 'todo',
          seq: 1,
          title: titleWithReferences,
          detail: null,
          folded: false,
          addedFolded: false,
          completed: false,
          resolution: null,
          createdAt: '2026-01-01T00:00:00Z',
          comment: null,
        },
      },
    },
    as: 'link',
  },
} satisfies Meta<typeof PendingTitle>

export default meta
type Story = StoryObj<typeof meta>

export const Pressable: Story = {
  name: 'The title shows its code on a background and its references as links',
}

export const Still: Story = {
  name: 'The references of the title look the same but are not links',
  args: { as: 'still' },
}
