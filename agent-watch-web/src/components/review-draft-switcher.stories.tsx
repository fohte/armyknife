import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { ReviewDraftSwitcher } from '#components/review-draft-switcher'

const draft = (
  id: string,
  kind: ReviewDocumentSummary['kind'],
  target: ReviewDocumentSummary['target'],
): ReviewDocumentSummary => ({
  id,
  kind,
  target,
  isEditor: false,
  canSave: true,
  canFinish: true,
})

const mixedDrafts = [
  draft('fixture-issue-comment', 'issue_comment', {
    repository: 'example/web-app',
    issueNumber: 412,
    title: '配信が 4 件目から届かない',
  }),
  draft('fixture-pr-draft', 'pr_draft', {
    repository: 'example/web-app',
    branch: 'feature/retry-limit',
  }),
  draft('fixture-review-replies', 'review_replies', {
    repository: 'example/web-app',
    pullRequestNumber: 2049,
    threadCount: 2,
  }),
  draft('fixture-draft', 'draft', { path: 'docs/retry-plan.md' }),
]

const newIssueDrafts = [
  '再送の上限を API で受け取る',
  '設定画面から再送の上限を変えられるようにする',
  '再送の失敗を配信ログに残す',
  '再送の上限に達したら担当者へ通知する',
  '再送の待ち時間を送信先ごとに変える',
  '再送の設定の説明をドキュメントに足す',
].map((title, index) =>
  draft(`fixture-new-issue-${String(index)}`, 'draft', {
    repository: 'example/web-app',
    title,
  }),
)

const manyDrafts = Array.from({ length: 24 }, (_, index) =>
  draft(`fixture-many-${String(index)}`, 'issue_comment', {
    repository: 'example/web-app',
    issueNumber: 400 + index,
  }),
)

const viewport = (size: 'desktop' | 'phone') => (Story: ComponentType) => (
  <div
    className="session-status-panel"
    data-size={size}
    style={{
      width: size === 'phone' ? '390px' : '640px',
      height: '480px',
      background: '#0f0f0f',
      color: '#fafafa',
    }}
  >
    <Story />
  </div>
)

const meta = {
  component: ReviewDraftSwitcher,
  args: {
    summaries: mixedDrafts,
    selectedId: 'fixture-pr-draft',
    onSelect: () => undefined,
    children: <p className="m-0 p-4">Fixture draft body</p>,
  },
} satisfies Meta<typeof ReviewDraftSwitcher>

export default meta
type Story = StoryObj<typeof meta>

export const MixedDrafts: Story = {
  name: 'The row shows the position, kind, and name of the second of four drafts',
  decorators: [viewport('desktop')],
}

export const ListIsOpen: Story = {
  name: 'The open list covers the body and marks the selected draft',
  decorators: [viewport('desktop')],
  args: { defaultOpen: true },
}

export const NewIssueDrafts: Story = {
  name: 'New issue drafts of one repository are listed by their titles',
  decorators: [viewport('desktop')],
  args: {
    summaries: newIssueDrafts,
    selectedId: 'fixture-new-issue-1',
    defaultOpen: true,
  },
}

export const NewIssueDraftsOnPhone: Story = {
  name: 'The phone list has taller rows and cuts long titles short',
  decorators: [viewport('phone')],
  args: {
    summaries: newIssueDrafts,
    selectedId: 'fixture-new-issue-1',
    defaultOpen: true,
  },
}

export const NewIssueWithoutTitle: Story = {
  name: 'A new issue draft without a title is named after its repository',
  decorators: [viewport('desktop')],
  args: {
    summaries: [
      draft('fixture-untitled', 'draft', { repository: 'example/web-app' }),
      ...newIssueDrafts,
    ],
    selectedId: 'fixture-untitled',
  },
}

export const ListIsLongerThanThePanel: Story = {
  name: 'A list longer than the panel scrolls inside itself',
  decorators: [viewport('desktop')],
  args: {
    summaries: manyDrafts,
    selectedId: 'fixture-many-0',
    defaultOpen: true,
  },
}

export const SingleDraft: Story = {
  name: 'A single draft has no switch row',
  decorators: [viewport('desktop')],
  args: {
    summaries: mixedDrafts.slice(0, 1),
    selectedId: 'fixture-issue-comment',
  },
}
