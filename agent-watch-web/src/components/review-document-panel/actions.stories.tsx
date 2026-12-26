import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { ReviewDocumentActions } from '#components/review-document-panel/actions'
import type { ReviewDocumentSummary } from '#components/review-document-summary'

const issueComment: ReviewDocumentSummary = {
  id: 'fixture-issue-comment',
  kind: 'issue_comment',
  target: {
    repository: 'example/service',
    issueNumber: 42,
    title: 'Delivery retries stop too early',
  },
  startedAt: Date.now() - 60_000,
  canSave: true,
  canFinish: true,
}

const prDraft: ReviewDocumentSummary = {
  id: 'fixture-pr-draft',
  kind: 'pr_draft',
  target: { repository: 'example/service', branch: 'feature/retry-limit' },
  startedAt: Date.now() - 60_000,
  canSave: true,
  canFinish: true,
}

const existingPrDraft: ReviewDocumentSummary = {
  ...prDraft,
  target: {
    repository: 'example/service',
    branch: 'feature/retry-limit',
    pullRequestNumber: 73,
  },
}

const prDraftWithUnavailableLookup: ReviewDocumentSummary = {
  ...prDraft,
  target: {
    repository: 'example/service',
    branch: 'feature/retry-limit',
    pullRequestLookupUnavailable: true,
  },
}

const newIssueDraft: ReviewDocumentSummary = {
  id: 'fixture-new-issue',
  kind: 'draft',
  target: { repository: 'example/service' },
  startedAt: Date.now() - 60_000,
  canSave: true,
  canFinish: true,
}

const viewport = (
  Story: ComponentType,
  { parameters }: { parameters: Record<string, unknown> },
) => (
  <div
    className="session-review-panel"
    data-size={parameters['phone'] === true ? 'phone' : 'desktop'}
    style={{
      width: parameters['phone'] === true ? '390px' : '640px',
      minHeight: '120px',
      display: 'flex',
      flexDirection: 'column',
    }}
  >
    <Story />
  </div>
)

const phone = {
  parameters: { phone: true, viewport: { defaultViewport: 'mobile1' } },
}

const meta = {
  component: ReviewDocumentActions,
  args: {
    summary: issueComment,
    canSave: true,
    canFinish: true,
    frontmatter: { submit: false },
    body: 'The fourth delivery is not sent when the destination is slow.',
    status: 'idle',
    unsavedChanges: false,
    newerVersionAvailable: false,
    error: null,
    editorUnresponsive: false,
    onDiscardEditorInput: () => undefined,
    onSave: () => undefined,
    onFinish: () => undefined,
    onApproveForTranslation: () => undefined,
    onSubmit: () => undefined,
  },
  decorators: [viewport],
} satisfies Meta<typeof ReviewDocumentActions>

export default meta
type Story = StoryObj<typeof meta>

export const IssueCommentCanBePosted: Story = {
  name: 'An issue comment can be sent back or posted immediately',
}

export const EnglishRepoDraftAwaitsTranslation: Story = {
  name: 'The Japanese pull request draft shows translation as its next step',
  args: {
    summary: prDraft,
    frontmatter: {
      title: 'Make the retry limit configurable',
      steps: { 'ready-for-translation': false, submit: false },
    },
    body: '再送の上限を設定で変えられるようにする',
  },
}

export const EnglishRepoDraftCanCreatePr: Story = {
  name: 'The translated pull request draft is ready to create',
  args: {
    summary: prDraft,
    frontmatter: {
      title: 'Make the retry limit configurable',
      steps: { 'ready-for-translation': false, submit: false },
    },
    body: 'Make the retry limit configurable for slow destinations.',
  },
}

export const EnglishRepoDraftCanUpdatePr: Story = {
  name: 'The draft updates the existing pull request',
  args: {
    summary: existingPrDraft,
    frontmatter: {
      title: 'Make the retry limit configurable',
      steps: { 'ready-for-translation': false, submit: false },
    },
    body: 'Make the retry limit configurable for slow destinations.',
  },
}

export const EnglishRepoDraftHasUnavailablePrLookup: Story = {
  name: 'An unavailable PR lookup keeps the action label neutral',
  args: {
    summary: prDraftWithUnavailableLookup,
    frontmatter: {
      title: 'Make the retry limit configurable',
      steps: { 'ready-for-translation': false, submit: false },
    },
    body: 'Make the retry limit configurable for slow destinations.',
  },
}

export const CommentIsPosting: Story = {
  name: 'The action row shows that an issue comment is being posted',
  args: {
    status: 'submitting',
    pendingAction: 'post_comment',
  },
}

const draft: ReviewDocumentSummary = {
  id: 'fixture-draft',
  kind: 'draft',
  target: { path: 'docs/sample-notes.md' },
  startedAt: Date.now() - 60_000,
  canSave: true,
  canFinish: true,
}

export const DraftCanBeFinished: Story = {
  name: 'A plain draft explains what Finish does below the buttons',
  args: { summary: draft, unsavedChanges: true },
}

export const PhoneDraftCanBeFinished: Story = {
  name: 'On a phone Save sits left of a Finish button that takes the rest of the width',
  ...phone,
  args: { summary: draft },
}

export const NewIssueCanBeCreated: Story = {
  name: 'A new issue draft can be sent back or created immediately',
  args: {
    summary: newIssueDraft,
  },
}

export const NewIssueIsBeingCreated: Story = {
  name: 'The dimmed action row says the new issue is being created',
  args: {
    summary: newIssueDraft,
    status: 'submitting',
    pendingAction: 'create_issue',
  },
}

export const NewerDraftVersionIsAvailable: Story = {
  name: 'The action area notes that a newer draft version is available',
  args: {
    summary: prDraft,
    newerVersionAvailable: true,
  },
}

export const EditorUnsavedRefusesPrimaryButton: Story = {
  name: 'An alert above the buttons says Create PR was refused for unsaved input in tmux',
  args: {
    summary: prDraft,
    refusedButtonLabel: 'Create PR',
  },
}

export const EditorUnsavedRefusesSendBack: Story = {
  name: 'An alert above the buttons says Send back was refused for unsaved input in tmux',
  args: {
    summary: prDraft,
    refusedButtonLabel: 'Send back',
  },
}

export const UnresponsiveEditorOffersDiscard: Story = {
  name: 'An alert offers to discard the tmux input of an unresponsive editor and create the PR',
  args: {
    summary: prDraft,
    refusedButtonLabel: 'Create PR',
    editorUnresponsive: true,
  },
}

export const PhoneUnresponsiveEditorOffersDiscard: Story = {
  ...phone,
  name: 'On a phone the discard button of the unresponsive editor alert spans the width',
  args: {
    summary: prDraft,
    refusedButtonLabel: 'Create PR',
    editorUnresponsive: true,
  },
}

export const CommentPostingFailed: Story = {
  name: 'The action row keeps the draft after a posting error',
  args: {
    status: 'error',
    error: 'Could not post the comment.',
  },
}

export const PhoneIssueCommentCanBePosted: Story = {
  ...phone,
  name: 'On a phone Save keeps its text width while Send back and Post comment share the rest',
}
