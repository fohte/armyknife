import '#components/review-document-panel/actions.css'

import {
  refusedActionTitle,
  reviewDocumentActionLabel,
} from '#components/review-document-action-label'
import { isJsonObject } from '#components/review-document-panel/json'
import {
  isNewIssueDraft,
  type ReviewDocumentSummary,
} from '#components/review-document-summary'
import type { ReviewDocumentAction } from '#session-operation-types'
import type { JsonValue } from '#types'

// `Create PR` reads as `create the PR` inside a sentence, while a numbered
// `Update PR #42` takes no article.
function refusedActionPhrase(buttonLabel: string) {
  return `${buttonLabel.charAt(0).toLowerCase()}${buttonLabel.slice(1)}`.replace(
    /^(\w+) (?=(PR|issue|comment|replies)$)/,
    '$1 the ',
  )
}

type ReviewDocumentActionsProps = {
  summary?: ReviewDocumentSummary | undefined
  isMobile: boolean
  canSave: boolean
  canFinish: boolean
  frontmatter: JsonValue
  body: string
  status: 'idle' | 'saving' | 'saved' | 'error' | 'finishing' | 'submitting'
  pendingAction?: ReviewDocumentAction | undefined
  unsavedChanges: boolean
  newerVersionAvailable: boolean
  error: string | null
  refusedButtonLabel?: string | undefined
  editorUnresponsive: boolean
  onDiscardEditorInput: () => void
  onSave: () => void
  onFinish: (buttonLabel: string) => void
  onApproveForTranslation: () => void
  onSubmit: (action: ReviewDocumentAction) => void
}

export function ReviewDocumentActions({
  summary,
  isMobile,
  canSave,
  canFinish,
  frontmatter,
  body,
  status,
  pendingAction,
  unsavedChanges,
  newerVersionAvailable,
  error,
  refusedButtonLabel,
  editorUnresponsive,
  onDiscardEditorInput,
  onSave,
  onFinish,
  onApproveForTranslation,
  onSubmit,
}: ReviewDocumentActionsProps) {
  const busy =
    status === 'saving' || status === 'finishing' || status === 'submitting'
  const kind = summary?.kind
  const isNewIssue = isNewIssueDraft(summary)
  const creatingIssue =
    status === 'submitting' && pendingAction === 'create_issue'
  const stepsValue = isJsonObject(frontmatter) ? frontmatter['steps'] : null
  const steps =
    stepsValue !== undefined && isJsonObject(stepsValue) ? stepsValue : null
  const requiresTranslation =
    kind === 'pr_draft' && steps !== null && 'ready-for-translation' in steps
  const draftText = `${
    isJsonObject(frontmatter) && typeof frontmatter['title'] === 'string'
      ? frontmatter['title']
      : ''
  }\n${body}`
  const hasJapanese = /[\u3040-\u30ff\u3400-\u9fff]/u.test(draftText)
  const prStage = hasJapanese ? 1 : 3
  const prDraftLabel = reviewDocumentActionLabel('create_pr', summary)
  const prDraftNextStep =
    summary?.target.pullRequestNumber !== undefined
      ? `update PR #${String(summary.target.pullRequestNumber)}`
      : summary?.target.pullRequestLookupUnavailable === true
        ? 'submit the PR'
        : 'create the PR'
  const primaryAction =
    kind === 'issue_comment'
      ? 'post_comment'
      : kind === 'pr_draft'
        ? 'create_pr'
        : kind === 'review_replies'
          ? 'post_replies'
          : kind === 'issue_body'
            ? 'update_issue'
            : isNewIssue
              ? 'create_issue'
              : null
  const primaryLabel =
    kind === 'issue_comment'
      ? 'Post comment'
      : kind === 'pr_draft'
        ? requiresTranslation && prStage === 1
          ? 'Approve for translation'
          : prDraftLabel
        : kind === 'review_replies'
          ? 'Post replies'
          : kind === 'issue_body'
            ? 'Update issue'
            : isNewIssue
              ? creatingIssue
                ? 'Creating issue…'
                : 'Create issue'
              : 'Finish'
  const actionLabel =
    pendingAction === 'post_comment'
      ? 'Posting comment…'
      : pendingAction === 'create_pr'
        ? summary?.target.pullRequestNumber !== undefined
          ? `Updating PR #${String(summary.target.pullRequestNumber)}…`
          : summary?.target.pullRequestLookupUnavailable === true
            ? 'Submitting PR…'
            : 'Creating PR…'
        : pendingAction === 'post_replies'
          ? 'Posting replies…'
          : pendingAction === 'update_issue'
            ? 'Updating issue…'
            : null
  const directHelp =
    kind === 'issue_comment'
      ? `Post comment posts it to #${String(summary?.target.issueNumber ?? '')} right away. Send back returns your edits to the session.`
      : kind === 'pr_draft' && requiresTranslation && prStage === 1
        ? `The session translates the title and body to English right away. You review the English draft next, then ${prDraftNextStep}.`
        : kind === 'pr_draft'
          ? summary?.target.pullRequestLookupUnavailable === true
            ? `Submit PR submits the pull request draft on ${summary.target.repository ?? 'the repository'} right away. Send back returns your edits to the session.`
            : summary?.target.pullRequestNumber === undefined
              ? `Create PR creates the PR on ${summary?.target.repository ?? 'the repository'} right away. Send back returns your edits to the session.`
              : `${prDraftLabel} updates the existing PR on ${summary.target.repository ?? 'the repository'} right away. Send back returns your edits to the session.`
          : kind === 'review_replies'
            ? `Post replies posts them on PR #${String(summary?.target.pullRequestNumber ?? '')} right away. Send back returns your edits to the session.`
            : isNewIssue
              ? `Create issue creates it on ${summary?.target.repository ?? 'the repository'} right away. Send back returns your edits to the session.`
              : `Update issue updates it right away. Send back returns your edits to the session.`
  const sendBackTitle =
    kind === 'issue_comment'
      ? 'Close the editor without approving. The session reads your edits and revises the comment.'
      : kind === 'review_replies'
        ? 'Close the editor without approving. The session reads your edits and revises the replies.'
        : 'Close the editor without approving. The session reads your edits and revises the draft.'
  const editorRefusalAlert = () => {
    if (refusedButtonLabel === undefined) return null
    const action = refusedActionPhrase(refusedButtonLabel)
    return (
      <div className="review-document-editor-unsaved" role="alert">
        <span aria-hidden="true" />
        <div>
          <strong>{`${refusedActionTitle(refusedButtonLabel)} · the editor in tmux ${editorUnresponsive ? 'is not responding' : 'has unsaved input'}`}</strong>
          <span>
            {editorUnresponsive
              ? `It may have unsaved input. Press ${refusedButtonLabel} to try again, or discard that input and ${action} now. Your edits here are kept.`
              : `Save or discard it in tmux, then press ${refusedButtonLabel} again. Your edits here are kept.`}
          </span>
        </div>
        {editorUnresponsive ? (
          <p>
            <button
              // The refused button can be gone, for example after Japanese
              // text turns `Create PR` into `Approve for translation`.
              disabled={
                !canFinish ||
                busy ||
                (refusedButtonLabel !== primaryLabel &&
                  refusedButtonLabel !== 'Send back')
              }
              type="button"
              onClick={onDiscardEditorInput}
            >
              {`Discard tmux input and ${action}`}
            </button>
          </p>
        ) : null}
      </div>
    )
  }

  return (
    <footer className="review-document-actions review-document-direct-actions">
      {newerVersionAvailable ? (
        <p className="review-document-newer-version" role="status">
          A newer draft version is available. Your edits are still here.
        </p>
      ) : null}
      {primaryAction === null ? (
        <>
          {editorRefusalAlert()}
          <div className="review-document-direct-button-row">
            <span aria-live="polite" className="review-document-status">
              {status === 'saving'
                ? 'Saving…'
                : status === 'saved'
                  ? 'Saved'
                  : status === 'finishing'
                    ? 'Finishing review…'
                    : status === 'submitting'
                      ? (actionLabel ?? 'Working…')
                      : (error ?? (unsavedChanges ? 'Unsaved changes' : ''))}
            </span>
            {error === null ? null : (
              <span className="review-document-error" role="alert">
                {error}
              </span>
            )}
            {isMobile ? null : (
              <button
                className="review-document-save"
                disabled={!canSave || busy}
                type="button"
                onClick={onSave}
              >
                Save
              </button>
            )}
            <button
              className="review-document-finish"
              disabled={!canFinish || busy}
              type="button"
              onClick={() => {
                onFinish('Finish')
              }}
            >
              Finish
            </button>
          </div>
          {summary === undefined ? null : (
            <p className="review-document-direct-help">
              Finish saves and closes the editor. The session reads the file
              again.
            </p>
          )}
        </>
      ) : (
        <>
          {requiresTranslation ? (
            <ol
              aria-label={
                summary?.target.pullRequestNumber !== undefined
                  ? `Steps to update PR #${String(summary.target.pullRequestNumber)}`
                  : summary?.target.pullRequestLookupUnavailable === true
                    ? 'Steps to submit the PR'
                    : 'Steps to create the PR'
              }
              className="review-document-pr-stages"
            >
              {['Review', 'Translate', prDraftLabel].map((label, index) => {
                const current = index === (prStage === 1 ? 0 : 2)
                const done = index < (prStage === 1 ? 0 : 2)
                return (
                  <li
                    aria-current={current ? 'step' : 'false'}
                    key={label}
                    data-current={current}
                    data-complete={done}
                  >
                    <span>{done ? '✓' : String(index + 1)}</span>
                    {label}
                    <span
                      aria-hidden="true"
                      style={{
                        display: index < 2 ? 'inline' : 'none',
                        marginLeft: '2px',
                      }}
                    >
                      —
                    </span>
                  </li>
                )
              })}
            </ol>
          ) : null}
          {editorRefusalAlert()}
          <div
            className="review-document-direct-button-row"
            data-creating={creatingIssue}
          >
            {isMobile ? null : (
              <button
                className="review-document-save"
                disabled={!canSave || busy}
                type="button"
                onClick={onSave}
              >
                Save
              </button>
            )}
            <button
              className="review-document-send-back"
              disabled={!canFinish || busy}
              title={sendBackTitle}
              type="button"
              onClick={() => {
                onFinish('Send back')
              }}
            >
              Send back
            </button>
            <button
              className="review-document-finish"
              disabled={!canFinish || busy}
              type="button"
              onClick={() => {
                if (
                  kind === 'pr_draft' &&
                  requiresTranslation &&
                  prStage === 1
                ) {
                  onApproveForTranslation()
                } else {
                  onSubmit(primaryAction)
                }
              }}
            >
              {primaryLabel}
            </button>
          </div>
          {error === null ? null : (
            <span className="review-document-error" role="alert">
              {error}
            </span>
          )}
          <p className="review-document-direct-help">{directHelp}</p>
        </>
      )}
    </footer>
  )
}
