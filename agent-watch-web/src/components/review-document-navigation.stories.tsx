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
  name: 'An issue comment draft shows its target, opened time, title, and description',
}

const existingPullRequest = {
  id: 'fixture-pr-draft',
  kind: 'pr_draft',
  target: {
    repository: 'example/web-app',
    branch: 'feature/retry-limit',
    pullRequestNumber: 2049,
  },
  startedAt: Date.now() - 180_000,
  canSave: true,
  canFinish: true,
} as const

export const ExistingPullRequest: Story = {
  name: 'A draft of an existing PR links its number and shows the branch',
  args: { summary: existingPullRequest },
}

export const ExistingPullRequestOnPhone: Story = {
  name: 'On a phone, a draft of an existing PR links its number and omits the branch',
  args: { summary: existingPullRequest },
  decorators: [
    (Story) => (
      <div
        className="session-review-panel"
        data-size="phone"
        style={{ width: 390 }}
      >
        <Story />
      </div>
    ),
  ],
}

export const NewPullRequest: Story = {
  name: 'A draft of a PR that does not exist yet shows its branch without a link',
  args: {
    summary: {
      ...existingPullRequest,
      target: {
        repository: 'example/web-app',
        branch: 'feature/retry-limit',
      },
    },
  },
}

export const ReviewReplies: Story = {
  name: 'A review replies draft links the PR number',
  args: {
    summary: {
      ...existingPullRequest,
      kind: 'review_replies',
      target: {
        repository: 'example/web-app',
        pullRequestNumber: 2049,
        threadCount: 2,
      },
    },
  },
}
