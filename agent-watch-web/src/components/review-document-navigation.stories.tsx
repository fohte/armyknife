import type { Meta, StoryObj } from '@storybook/react-vite'

import { ReviewDocumentNavigation } from '#components/review-document-navigation'

const issueComment = {
  id: 'fixture-issue-comment',
  kind: 'issue_comment',
  target: {
    repository: 'example/web-app',
    issueNumber: 412,
    title: '配信が 4 件目から届かない',
  },
  startedAt: Date.now() - 180_000,
  isEditor: true,
  canSave: true,
  canFinish: true,
} as const

const meta = {
  component: ReviewDocumentNavigation,
  args: {
    summary: issueComment,
  },
} satisfies Meta<typeof ReviewDocumentNavigation>

export default meta
type Story = StoryObj<typeof meta>

export const OneDraftIsSelected: Story = {
  name: 'An issue comment draft shows its target, title, and description',
}
