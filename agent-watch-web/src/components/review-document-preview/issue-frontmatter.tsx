import '#components/review-document-preview.css'

import { useState } from 'react'

import { isImeKey } from '#components/compose-keys'
import { ReviewDocumentIssueReference } from '#components/review-document-issue-reference'
import { ReviewDocumentLabels } from '#components/review-document-labels'
import { isJsonObject } from '#components/review-document-panel/json'
import { initials } from '#components/review-document-preview/initials'
import { ReviewDocumentTitleField } from '#components/review-document-title-field'
import type { JsonValue } from '#types'

function stringList(value: JsonValue | undefined): string[] {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === 'string')
    : []
}

function AddIssueValue({
  buttonLabel,
  inputLabel,
  placeholder,
  parent = false,
  disabled,
  onAdd,
}: {
  buttonLabel: string
  inputLabel: string
  placeholder: string
  parent?: boolean
  disabled: boolean
  onAdd: (value: string) => void
}) {
  const [adding, setAdding] = useState(false)
  const [value, setValue] = useState('')
  const commit = () => {
    const nextValue = value.trim()
    if (nextValue.length > 0) onAdd(nextValue)
    setValue('')
    setAdding(false)
  }
  if (adding) {
    return (
      <input
        aria-label={inputLabel}
        autoFocus
        className={`review-document-issue-add-field${parent ? ' review-document-issue-add-field--parent' : ''}`}
        disabled={disabled}
        placeholder={placeholder}
        value={value}
        onChange={(event) => {
          setValue(event.currentTarget.value)
        }}
        onBlur={commit}
        onKeyDown={(event) => {
          if (isImeKey(event)) return
          if (event.key === 'Escape') {
            setValue('')
            setAdding(false)
          }
          if (event.key !== 'Enter') return
          event.preventDefault()
          commit()
        }}
      />
    )
  }
  return (
    <button
      aria-label={inputLabel}
      className={`review-document-issue-add-button${parent ? ' review-document-issue-add-button--parent' : ''}`}
      disabled={disabled}
      type="button"
      onClick={() => {
        setAdding(true)
      }}
    >
      {buttonLabel}
    </button>
  )
}

export function IssueFrontmatter({
  frontmatter,
  relatedIssueTitles,
  labelSuggestions,
  showMilestone,
  disabled,
  onChange,
}: {
  frontmatter: JsonValue
  relatedIssueTitles: Readonly<Record<string, string>>
  labelSuggestions: readonly string[]
  showMilestone: boolean
  disabled: boolean
  onChange: (frontmatter: JsonValue) => void
}) {
  const values = isJsonObject(frontmatter) ? frontmatter : {}
  const title = typeof values['title'] === 'string' ? values['title'] : ''
  const labels = stringList(values['labels'])
  const assignees = stringList(values['assignees'])
  const milestone =
    typeof values['milestone'] === 'string' ? values['milestone'] : ''
  const parentIssue =
    typeof values['parentIssue'] === 'string' ? values['parentIssue'] : ''
  const subIssues = stringList(values['subIssues'])
  const update = (name: string, value: JsonValue) => {
    onChange({ ...values, [name]: value })
  }
  const addListValue = (
    name: 'labels' | 'assignees' | 'subIssues',
    value: string,
  ) => {
    const nextValue = value.trim()
    if (nextValue.length > 0)
      update(name, [...stringList(values[name]), nextValue])
  }

  return (
    <section
      aria-label="Frontmatter"
      className="review-document-frontmatter review-document-issue-frontmatter"
    >
      <h2>FRONTMATTER</h2>
      <ReviewDocumentTitleField
        label="Title"
        ariaLabel="Issue title"
        disabled={disabled}
        value={title}
        onChange={(value) => {
          update('title', value)
        }}
      />
      <dl className="review-document-issue-fields">
        <dt>Labels</dt>
        <dd className="review-document-issue-labels">
          <ReviewDocumentLabels
            disabled={disabled}
            labels={labels}
            suggestions={labelSuggestions}
            onChange={(nextLabels) => {
              update('labels', nextLabels)
            }}
          />
        </dd>
        <dt>Assignees</dt>
        <dd className="review-document-issue-assignees">
          <div className="review-document-issue-chips">
            {assignees.map((assignee, index) => (
              <span
                key={`${assignee}-${String(index)}`}
                className="review-document-issue-chip review-document-issue-chip--assignee"
              >
                <span aria-hidden="true">{initials(assignee)}</span>
                {assignee}
                <button
                  aria-label={`Remove assignee ${assignee}`}
                  disabled={disabled}
                  type="button"
                  onClick={() => {
                    update(
                      'assignees',
                      assignees.filter((_, i) => i !== index),
                    )
                  }}
                >
                  ×
                </button>
              </span>
            ))}
            <AddIssueValue
              buttonLabel="+ Add assignee"
              inputLabel="Add assignee"
              placeholder="Add assignee"
              disabled={disabled}
              onAdd={(value) => {
                addListValue('assignees', value)
              }}
            />
          </div>
        </dd>
        {showMilestone ? (
          <>
            <dt>Milestone</dt>
            <dd>
              <input
                aria-label="Milestone"
                className="review-document-issue-milestone"
                disabled={disabled}
                placeholder="No milestone"
                value={milestone}
                onChange={(event) => {
                  const value = event.currentTarget.value
                  // An empty string would be looked up as a milestone name.
                  update('milestone', value.trim().length === 0 ? null : value)
                }}
                // Trimmed only on blur so spaces between words can be typed.
                onBlur={() => {
                  if (milestone !== milestone.trim())
                    update('milestone', milestone.trim() || null)
                }}
              />
            </dd>
          </>
        ) : null}
        <dt>Parent issue</dt>
        <dd className="review-document-issue-parent">
          {parentIssue.length > 0 ? (
            <div className="review-document-issue-reference">
              <ReviewDocumentIssueReference
                reference={parentIssue}
                title={relatedIssueTitles[parentIssue]}
              />
              <button
                aria-label="Clear parent issue"
                disabled={disabled}
                type="button"
                onClick={() => {
                  update('parentIssue', null)
                }}
              >
                ×
              </button>
            </div>
          ) : null}
          <AddIssueValue
            buttonLabel="Set parent"
            inputLabel="Set parent issue"
            placeholder="owner/repo#123"
            parent
            disabled={disabled}
            onAdd={(value) => {
              update('parentIssue', value)
            }}
          />
        </dd>
        <dt>Sub-issues</dt>
        <dd className="review-document-issue-sub-items">
          {subIssues.map((subIssue, index) => (
            <span
              key={`${subIssue}-${String(index)}`}
              className="review-document-issue-reference"
            >
              <ReviewDocumentIssueReference
                reference={subIssue}
                title={relatedIssueTitles[subIssue]}
              />
              <button
                aria-label={`Remove sub-issue ${subIssue}`}
                disabled={disabled}
                type="button"
                onClick={() => {
                  update(
                    'subIssues',
                    subIssues.filter((_, i) => i !== index),
                  )
                }}
              >
                ×
              </button>
            </span>
          ))}
          <AddIssueValue
            buttonLabel="+ Add sub-issue"
            inputLabel="Add sub-issue"
            placeholder="owner/repo#123"
            disabled={disabled}
            onAdd={(value) => {
              addListValue('subIssues', value)
            }}
          />
        </dd>
      </dl>
    </section>
  )
}
