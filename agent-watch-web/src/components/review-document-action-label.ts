import type { ReviewDocumentSummary } from '#components/review-document-summary'
import type { ReviewDocumentAction } from '#session-operation-types'

// Only the first letter changes case, so that `PR` and the pull request number
// stay as the button shows them.
export function refusedActionTitle(buttonLabel: string) {
  return `Did not ${buttonLabel.charAt(0).toLowerCase()}${buttonLabel.slice(1)}`
}

export function reviewDocumentActionLabel(
  action: ReviewDocumentAction,
  summary?: Pick<ReviewDocumentSummary, 'target'>,
) {
  switch (action) {
    case 'post_comment':
      return 'Post comment'
    case 'create_pr':
      return summary?.target.pullRequestNumber !== undefined
        ? `Update PR #${String(summary.target.pullRequestNumber)}`
        : summary?.target.pullRequestLookupUnavailable === true
          ? 'Submit PR'
          : 'Create PR'
    case 'post_replies':
      return 'Post replies'
    case 'update_issue':
      return 'Update issue'
    case 'create_issue':
      return 'Create issue'
  }
}

// What the button did, to go before the issue or pull request it did it to.
export function reviewDocumentDidLabel(
  action: ReviewDocumentAction,
  summary: Pick<ReviewDocumentSummary, 'target'>,
) {
  switch (action) {
    case 'post_comment':
      return 'Posted comment on'
    case 'create_pr':
      return summary.target.pullRequestNumber !== undefined
        ? 'Updated'
        : summary.target.pullRequestLookupUnavailable === true
          ? 'Submitted'
          : 'Created'
    case 'post_replies':
      return 'Posted replies on'
    case 'update_issue':
      return 'Updated'
    case 'create_issue':
      return 'Created'
  }
}
