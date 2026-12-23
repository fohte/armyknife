import '#components/review-document-panel.css'

import { Maximize2 } from 'lucide-react'

import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import { MarkdownEditor } from '#components/markdown-editor'
import {
  ConflictDiff,
  ConflictDiffActions,
  PreviousReviewDocumentEdits,
} from '#components/review-document-conflict'
import type { ReviewDocumentPreviousEdit } from '#components/review-document-conflict-model'
import { ReviewDocumentNavigation } from '#components/review-document-navigation'
import { ReviewDocumentActions } from '#components/review-document-panel/actions'
import {
  isJsonObject,
  type JsonPathPart,
  updateAtPath,
} from '#components/review-document-panel/json'
import { ReviewDocumentPanelConflictStatus } from '#components/review-document-panel-conflict-status'
import { ReviewDocumentPanelFieldEditor } from '#components/review-document-panel-field-editor'
import { getReviewDocumentFrontmatterEntries } from '#components/review-document-panel-frontmatter'
import { ReviewDocumentPreview } from '#components/review-document-preview'
import {
  isNewIssueDraft,
  type ReviewDocumentSummary,
} from '#components/review-document-summary'
import { ReviewDocumentTitleField } from '#components/review-document-title-field'
import type { ReviewDocumentAction } from '#session-operation-types'
import type { JsonValue } from '#types'

type ReviewDocumentPanelProps = {
  summary?: ReviewDocumentSummary
  relatedIssueTitles?: Readonly<Record<string, string>> | undefined
  labelSuggestions?: readonly string[] | undefined
  isMobile?: boolean
  canSave?: boolean
  canFinish?: boolean
  onOpenFocus?: () => void
  baseDocument?: ReviewDocumentResponse | null
  frontmatter: JsonValue
  body: string
  status?: 'idle' | 'saving' | 'saved' | 'error' | 'finishing' | 'submitting'
  pendingAction?: ReviewDocumentAction | undefined
  unsavedChanges?: boolean
  newerVersionAvailable?: boolean
  conflict?: 'none' | 'synced' | 'band' | 'compare' | 'reedit'
  latestDocument?: ReviewDocumentResponse | null
  conflictUpdatedAt?: string | null
  syncedAt?: string | null
  previousEdits?: readonly ReviewDocumentPreviousEdit[]
  reeditLoadedAt?: string | null
  reeditBannerDismissed?: boolean
  refreshError?: string | null
  error?: string | null
  refusedButtonLabel?: string | undefined
  view?: 'edit' | 'preview'
  onFrontmatterChange?: (value: JsonValue) => void
  onBodyChange?: (value: string) => void
  onViewChange?: (view: 'edit' | 'preview') => void
  onSave?: () => void
  onFinish?: (buttonLabel: string) => void
  onApproveForTranslation?: () => void
  onSubmit?: (action: ReviewDocumentAction) => void
  onCompare?: () => void
  onBackToEditing?: () => void
  onDismissReeditBanner?: () => void
  onRetryLatest?: () => void
  onKeepMyVersion?: () => void
  onUseLatestAndReedit?: () => void
}

export function ReviewDocumentPanel({
  summary,
  relatedIssueTitles,
  labelSuggestions,
  isMobile = false,
  canSave = true,
  canFinish = true,
  onOpenFocus = () => undefined,
  baseDocument = null,
  frontmatter,
  body,
  status = 'idle',
  pendingAction,
  unsavedChanges = false,
  newerVersionAvailable = false,
  conflict = 'none',
  latestDocument = null,
  conflictUpdatedAt = null,
  syncedAt = null,
  previousEdits = [],
  reeditLoadedAt = null,
  reeditBannerDismissed = false,
  refreshError = null,
  error = null,
  refusedButtonLabel,
  view = 'preview',
  onFrontmatterChange = () => undefined,
  onBodyChange = () => undefined,
  onViewChange = () => undefined,
  onSave = () => undefined,
  onFinish = () => undefined,
  onApproveForTranslation = () => {
    onFinish('Approve for translation')
  },
  onSubmit = () => undefined,
  onCompare = () => undefined,
  onBackToEditing = () => undefined,
  onDismissReeditBanner = () => undefined,
  onRetryLatest = () => undefined,
  onKeepMyVersion = () => undefined,
  onUseLatestAndReedit = () => undefined,
}: ReviewDocumentPanelProps) {
  const busy =
    status === 'saving' || status === 'finishing' || status === 'submitting'
  const updateFrontmatter = (
    path: readonly JsonPathPart[],
    value: JsonValue,
  ) => {
    onFrontmatterChange(updateAtPath(frontmatter, path, value))
  }
  const frontmatterEntries = getReviewDocumentFrontmatterEntries(
    frontmatter,
    summary,
  )
  const isIssueDraft = isNewIssueDraft(summary)
  const isPrDraft = summary?.kind === 'pr_draft'
  const visibleFrontmatterEntries = frontmatterEntries
  const isIssueBody = summary?.kind === 'issue_body'
  const isApprovalDocument = isIssueBody || summary?.kind === 'review_replies'
  const isIssueDocument = isIssueBody || isIssueDraft
  const frontmatterTitle =
    isJsonObject(frontmatter) && typeof frontmatter['title'] === 'string'
      ? frontmatter['title']
      : ''
  const showFrontmatterEntries =
    visibleFrontmatterEntries === null || visibleFrontmatterEntries.length > 0
  const showFrontmatter = isIssueDraft
    ? view === 'edit' &&
      visibleFrontmatterEntries !== null &&
      visibleFrontmatterEntries.length > 0
    : !isApprovalDocument &&
      frontmatter !== null &&
      (isPrDraft || showFrontmatterEntries)
  const showConflictBand =
    conflict === 'band' || (conflict === 'reedit' && newerVersionAvailable)

  return (
    <article
      className={`review-document-panel${isIssueDraft ? ' review-document-panel--issue-draft' : ''}`}
      data-view={view}
      data-status={status}
    >
      <ReviewDocumentNavigation
        {...(summary === undefined ? {} : { summary })}
        title={frontmatterTitle}
        hideTitle={isIssueDocument}
        headingStatus={
          conflict === 'synced' && syncedAt !== null ? (
            <ReviewDocumentPanelConflictStatus
              status={{ type: 'synced', syncedAt }}
            />
          ) : null
        }
        notices={
          showConflictBand || previousEdits.length > 0 ? (
            <>
              {showConflictBand ? (
                <ReviewDocumentPanelConflictStatus
                  status={{
                    type: 'band',
                    conflictUpdatedAt,
                    onCompare,
                  }}
                />
              ) : null}
              {previousEdits.length > 0 ? (
                <PreviousReviewDocumentEdits
                  edits={previousEdits}
                  loadedAt={reeditLoadedAt}
                  dismissed={reeditBannerDismissed}
                  onDismiss={onDismissReeditBanner}
                />
              ) : null}
            </>
          ) : null
        }
      />
      <div
        className="review-document-content"
        onMouseDown={(event) => {
          if (event.button !== 0 || event.defaultPrevented) return
          const target = event.target
          if (!(target instanceof Element)) return
          if (target.closest('a, button, input[type="checkbox"]') === null)
            return
          const focusedElement = document.activeElement
          event.preventDefault()
          window.addEventListener(
            'mouseup',
            () => {
              if (focusedElement instanceof HTMLElement) focusedElement.blur()
            },
            { capture: true, once: true },
          )
        }}
      >
        {refreshError === null || conflict === 'compare' ? null : (
          <ReviewDocumentPanelConflictStatus
            status={{ type: 'refresh-error', message: refreshError }}
          />
        )}
        {conflict === 'compare' ? (
          <ConflictDiff
            baseDocument={baseDocument}
            frontmatter={frontmatter}
            body={body}
            latestDocument={latestDocument}
            latestUpdatedAt={conflictUpdatedAt}
            refreshError={refreshError}
            onBackToEditing={onBackToEditing}
            onRetryLatest={onRetryLatest}
          />
        ) : (
          <>
            {isIssueDocument ? (
              <ReviewDocumentPreview
                mode="frontmatter"
                {...(summary === undefined ? {} : { summary })}
                relatedIssueTitles={relatedIssueTitles}
                labelSuggestions={labelSuggestions}
                body={body}
                frontmatter={frontmatter}
                disabled={!canSave || busy}
                onFrontmatterChange={onFrontmatterChange}
              />
            ) : null}
            {showFrontmatter ? (
              <section
                className={`review-document-frontmatter${isPrDraft ? ' review-document-frontmatter--pr-draft' : ''}`}
                aria-label="Frontmatter"
              >
                <h2>FRONTMATTER</h2>
                {isPrDraft ? (
                  <ReviewDocumentTitleField
                    label="PR title"
                    ariaLabel="Draft title"
                    disabled={!canSave || busy}
                    value={frontmatterTitle}
                    onChange={(title) => {
                      if (isJsonObject(frontmatter)) {
                        onFrontmatterChange({ ...frontmatter, title })
                      }
                    }}
                  />
                ) : null}
                {visibleFrontmatterEntries !== null ? (
                  visibleFrontmatterEntries.length === 0 ? null : (
                    <dl className="review-document-fields">
                      {visibleFrontmatterEntries.map(([name, value]) => (
                        <ReviewDocumentPanelFieldEditor
                          key={name}
                          name={name}
                          path={[name]}
                          value={value}
                          disabled={!canSave || busy}
                          onChange={updateFrontmatter}
                        />
                      ))}
                    </dl>
                  )
                ) : (
                  <ReviewDocumentPanelFieldEditor
                    name="Frontmatter"
                    path={[]}
                    value={frontmatter}
                    disabled={!canSave || busy}
                    onChange={(path, value) => {
                      if (path.length === 0) onFrontmatterChange(value)
                    }}
                  />
                )}
              </section>
            ) : null}

            <section
              className="review-document-body-editor"
              aria-label="Document body"
            >
              <div className="review-document-body-heading">
                <h2>BODY</h2>
                <div className="review-document-body-toolbar">
                  {isMobile ? null : (
                    <button
                      aria-label="Open draft full width"
                      className="review-document-full-width"
                      type="button"
                      onClick={onOpenFocus}
                    >
                      <Maximize2 aria-hidden="true" size={13} />
                      <span>Full width</span>
                    </button>
                  )}
                  <div
                    className="review-document-view-toggle"
                    aria-label="Body view"
                  >
                    <button
                      aria-pressed={view === 'preview'}
                      type="button"
                      onClick={() => {
                        onViewChange('preview')
                      }}
                    >
                      Preview
                    </button>
                    <button
                      aria-pressed={view === 'edit'}
                      type="button"
                      onClick={() => {
                        onViewChange('edit')
                      }}
                    >
                      Edit
                    </button>
                  </div>
                </div>
              </div>
              <div className="review-document-body-columns">
                <div className="review-document-edit-column">
                  <MarkdownEditor
                    value={body}
                    disabled={!canSave || busy}
                    onChange={onBodyChange}
                  />
                </div>
                <div className="review-document-preview-column">
                  <ReviewDocumentPreview
                    {...(summary === undefined ? {} : { summary })}
                    body={body}
                    canSave={canSave && !busy}
                    onBodyChange={onBodyChange}
                  />
                </div>
              </div>
            </section>
          </>
        )}
      </div>

      {conflict === 'compare' ? (
        baseDocument === null || latestDocument === null ? null : (
          <ConflictDiffActions
            isMobile={isMobile}
            onKeepMyVersion={onKeepMyVersion}
            onUseLatestAndReedit={onUseLatestAndReedit}
          />
        )
      ) : (
        <ReviewDocumentActions
          summary={summary}
          isMobile={isMobile}
          canSave={canSave}
          canFinish={canFinish}
          frontmatter={frontmatter}
          body={body}
          status={status}
          pendingAction={pendingAction}
          unsavedChanges={unsavedChanges}
          newerVersionAvailable={conflict === 'none' && newerVersionAvailable}
          error={error}
          refusedButtonLabel={refusedButtonLabel}
          onSave={onSave}
          onFinish={onFinish}
          onApproveForTranslation={onApproveForTranslation}
          onSubmit={onSubmit}
        />
      )}
    </article>
  )
}
