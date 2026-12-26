import '#index.css'

import { EditorView } from '@codemirror/view'
import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { replaceDraftBody } from '#components/replace-draft-body.test'
import { ReviewDocumentPanel } from '#components/review-document-panel'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import type { JsonValue } from '#types'

let container: HTMLDivElement
let root: Root | null = null
let restoreClipboard: (() => void) | null = null
const actionSnapshots: {
  action: 'save' | 'finish'
  frontmatter: JsonValue
  body: string
}[] = []
const directActions: string[] = []

function ReviewDocumentHarness({
  status = 'idle',
}: {
  status?: 'idle' | 'saving' | 'saved' | 'error' | 'finishing'
}) {
  const [frontmatter, setFrontmatter] = useState<JsonValue>({
    title: 'Fixture title',
    enabled: false,
    attempts: 3,
    labels: ['first', 'second'],
    retry: { limit: 2, notify: false },
  })
  const [body, setBody] = useState('## Summary\n\nFixture body.')
  const [view, setView] = useState<'edit' | 'preview'>('preview')

  return (
    <div
      className="session-review-panel"
      data-size="phone"
      style={{ width: '390px', height: '844px', display: 'flex' }}
    >
      <ReviewDocumentPanel
        frontmatter={frontmatter}
        body={body}
        status={status}
        view={view}
        onFrontmatterChange={setFrontmatter}
        onBodyChange={setBody}
        onViewChange={setView}
        onSave={() =>
          actionSnapshots.push({ action: 'save', frontmatter, body })
        }
        onFinish={() =>
          actionSnapshots.push({ action: 'finish', frontmatter, body })
        }
      />
    </div>
  )
}

function DismissibleReeditPanel({ onDismiss }: { onDismiss: () => void }) {
  const [dismissed, setDismissed] = useState(false)
  return (
    <ReviewDocumentPanel
      summary={{
        id: 'fixture-pr-draft',
        kind: 'pr_draft',
        target: { repository: 'sample-owner/sample-repository' },
        canSave: true,
        canFinish: true,
      }}
      frontmatter={{ title: 'Latest title' }}
      body="Latest body"
      conflict="reedit"
      reeditLoadedAt="2026-11-29T09:35:00.000Z"
      reeditBannerDismissed={dismissed}
      previousEdits={[
        { field: 'PR title', value: 'My title' },
        {
          field: '## New',
          before: '',
          value: 'Novel.',
          isBodySection: true,
          sectionOrder: ['## What', '## Why', '## New'],
        },
      ]}
      onDismissReeditBanner={() => {
        setDismissed(true)
        onDismiss()
      }}
    />
  )
}

function IssueMetadataHarness({
  initialFrontmatter,
  initialView = 'edit',
  body = 'Sample issue body.',
}: {
  initialFrontmatter: JsonValue
  initialView?: 'edit' | 'preview'
  body?: string
}) {
  const [frontmatter, setFrontmatter] = useState(initialFrontmatter)
  const [view, setView] = useState(initialView)

  return (
    <div
      style={{
        width: '640px',
        height: '900px',
        display: 'flex',
        flexDirection: 'column',
      }}
    >
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-issue-draft',
          kind: 'draft',
          target: { repository: 'sample-owner/sample-repo' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={frontmatter}
        body={body}
        labelSuggestions={['sample-ops']}
        view={view}
        onFrontmatterChange={setFrontmatter}
        onViewChange={setView}
      />
    </div>
  )
}

function queryRequiredElement(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing test element: ${selector}`)
  return element
}

function issueLabelValues(): string[] {
  return Array.from(
    container.querySelectorAll(
      '.review-document-issue-labels .review-document-issue-chip',
    ),
    (chip) => chip.textContent.replace('×', '').trim(),
  )
}

beforeEach(() => {
  actionSnapshots.length = 0
  directActions.length = 0
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

async function captureIssueMetadataDimensions(
  summary: ReviewDocumentSummary,
  size: 'desktop' | 'phone',
) {
  const render = () => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <div
          className="session-review-panel"
          data-size={size}
          style={{
            width: size === 'phone' ? '390px' : '640px',
            height: size === 'phone' ? '844px' : '900px',
            display: 'flex',
          }}
        >
          <ReviewDocumentPanel
            summary={summary}
            frontmatter={{
              title: 'Sample issue title',
              labels: ['sample-label'],
              assignees: ['sample-user'],
              parentIssue: 'example/web-app#41',
              subIssues: ['example/web-app#43'],
              submit: false,
            }}
            relatedIssueTitles={{
              'example/web-app#41': 'Sample parent issue',
              'example/web-app#43': 'Sample sub-issue',
            }}
            body="Sample issue body."
            view="edit"
            isMobile={size === 'phone'}
          />
        </div>,
      ),
    )
  }
  render()

  const height = (element: Element | null) =>
    element?.getBoundingClientRect().height ?? null
  const width = (element: Element | null) =>
    element?.getBoundingClientRect().width ?? null
  const toggleToInput = async (selector: string) => {
    act(() => root?.unmount())
    root = null
    container.replaceChildren()
    render()
    const row = container.querySelector(selector)
    const button = row?.querySelector('.review-document-issue-add-button')
    const buttonHeight = height(button ?? null)
    const beforeHeight = height(row)
    if (button !== null && button !== undefined) {
      await act(async () => {
        await userEvent.click(button)
      })
    }
    const input = row?.querySelector('input.review-document-issue-add-field')
    const dimensions = {
      buttonHeight,
      inputHeight: height(input ?? null),
      rowHeightUnchanged:
        size === 'phone' ? beforeHeight === height(row) : null,
    }
    act(() => root?.unmount())
    root = null
    container.replaceChildren()
    return dimensions
  }

  const labels = container.querySelector('.review-document-issue-labels')
  const assignees = container.querySelector('.review-document-issue-assignees')
  const parent = container.querySelector('.review-document-issue-parent')
  const subIssues = container.querySelector('.review-document-issue-sub-items')
  const milestone = container.querySelector('input[aria-label="Milestone"]')
  const dimensions = {
    milestone:
      milestone === null
        ? null
        : {
            inputHeight: height(milestone),
            fillsValueColumn:
              width(milestone) === width(milestone.parentElement),
          },
    fieldLabelHeights: Array.from(
      container.querySelectorAll('.review-document-issue-fields > dt'),
    ).map(height),
    label: {
      chipHeight: height(
        labels?.querySelector('.review-document-issue-chip') ?? null,
      ),
      removeButtonWidth: width(
        labels?.querySelector('.review-document-issue-chip button') ?? null,
      ),
      addInputHeight: height(
        labels?.querySelector('input.review-document-issue-add-field') ?? null,
      ),
    },
    assignee: {
      chipHeight: height(
        assignees?.querySelector('.review-document-issue-chip') ?? null,
      ),
      removeButtonWidth: width(
        assignees?.querySelector('.review-document-issue-chip button') ?? null,
      ),
    },
    parent: {
      referenceHeight: height(
        parent?.querySelector('.review-document-issue-reference') ?? null,
      ),
      removeButtonWidth: width(
        parent?.querySelector('.review-document-issue-reference button') ??
          null,
      ),
    },
    subIssue: {
      referenceHeight: height(
        subIssues?.querySelector('.review-document-issue-reference') ?? null,
      ),
      removeButtonWidth: width(
        subIssues?.querySelector('.review-document-issue-reference button') ??
          null,
      ),
    },
    addAssignee: await toggleToInput('.review-document-issue-assignees'),
    setParent: await toggleToInput('.review-document-issue-parent'),
    addSubIssue: await toggleToInput('.review-document-issue-sub-items'),
  }
  return dimensions
}

const issueMetadataDimensionExpected = {
  desktop: {
    milestone: null,
    fieldLabelHeights: [28, 28, 28, 28],
    label: { chipHeight: 28, removeButtonWidth: 24, addInputHeight: 28 },
    assignee: { chipHeight: 28, removeButtonWidth: 24 },
    parent: { referenceHeight: 28, removeButtonWidth: 24 },
    subIssue: { referenceHeight: 28, removeButtonWidth: 24 },
    addAssignee: {
      buttonHeight: 28,
      inputHeight: 28,
      rowHeightUnchanged: null,
    },
    setParent: {
      buttonHeight: 28,
      inputHeight: 28,
      rowHeightUnchanged: null,
    },
    addSubIssue: {
      buttonHeight: 28,
      inputHeight: 28,
      rowHeightUnchanged: null,
    },
  },
  phone: {
    milestone: null,
    fieldLabelHeights: [44, 44, 44, 44],
    label: { chipHeight: 44, removeButtonWidth: 44, addInputHeight: 44 },
    assignee: { chipHeight: 44, removeButtonWidth: 44 },
    parent: { referenceHeight: 44, removeButtonWidth: 44 },
    subIssue: { referenceHeight: 44, removeButtonWidth: 44 },
    addAssignee: {
      buttonHeight: 44,
      inputHeight: 44,
      rowHeightUnchanged: true,
    },
    setParent: {
      buttonHeight: 44,
      inputHeight: 44,
      rowHeightUnchanged: true,
    },
    addSubIssue: {
      buttonHeight: 44,
      inputHeight: 44,
      rowHeightUnchanged: true,
    },
  },
}

const existingIssueMetadataDimensionExpected = {
  desktop: {
    ...issueMetadataDimensionExpected.desktop,
    milestone: { inputHeight: 28, fillsValueColumn: true },
    fieldLabelHeights: [28, 28, 28, 28, 28],
  },
  phone: {
    ...issueMetadataDimensionExpected.phone,
    milestone: { inputHeight: 44, fillsValueColumn: true },
    fieldLabelHeights: [44, 44, 44, 44, 44],
  },
}

const existingIssueDimensionSummary: ReviewDocumentSummary = {
  id: 'fixture-existing-issue',
  kind: 'issue_body',
  target: { repository: 'example/web-app', issueNumber: 42 },
  canSave: true,
  canFinish: true,
}

const newIssueDimensionSummary: ReviewDocumentSummary = {
  id: 'fixture-new-issue',
  kind: 'draft',
  target: { repository: 'example/web-app' },
  canSave: true,
  canFinish: true,
}

it.each([
  {
    name: 'an existing issue on desktop',
    summary: existingIssueDimensionSummary,
    size: 'desktop',
    expected: existingIssueMetadataDimensionExpected.desktop,
  },
  {
    name: 'an existing issue on phone',
    summary: existingIssueDimensionSummary,
    size: 'phone',
    expected: existingIssueMetadataDimensionExpected.phone,
  },
  {
    name: 'a new issue on phone',
    summary: newIssueDimensionSummary,
    size: 'phone',
    expected: issueMetadataDimensionExpected.phone,
  },
] as const)(
  'matches issue metadata dimensions for $name',
  async ({ summary, size, expected }) => {
    expect(await captureIssueMetadataDimensions(summary, size)).toEqual(
      expected,
    )
  },
)

function captureReviewDocumentHeadingLayout(size: 'desktop' | 'phone') {
  const summary: ReviewDocumentSummary = {
    id: 'fixture-issue-comment',
    kind: 'issue_comment',
    target: {
      repository: 'example/web-app',
      issueNumber: 42,
      title:
        'AnUnbrokenIssueTitleThatKeepsGoingAcrossTheViewportWithoutClippingOrEllipsisInBothDesktopAndPhoneLayouts',
    },
    canSave: true,
    canFinish: true,
  }
  const render = (conflict: 'synced' | 'reedit') => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <div
          className="session-review-panel"
          data-size={size}
          style={{
            width: size === 'phone' ? '390px' : '640px',
            display: 'flex',
          }}
        >
          <ReviewDocumentPanel
            summary={summary}
            frontmatter={{ title: 'Fixture title' }}
            body="Fixture body"
            conflict={conflict}
            syncedAt="2026-11-29T09:35:00.000Z"
            conflictUpdatedAt="2026-11-29T09:35:00.000Z"
            newerVersionAvailable
            previousEdits={[{ field: 'Issue title', value: 'Earlier title' }]}
          />
        </div>,
      ),
    )
  }
  const cleanup = () => {
    act(() => root?.unmount())
    root = null
    container.replaceChildren()
  }

  render('synced')
  const header = container.querySelector('.review-document-header')
  const context = container.querySelector('.review-document-heading-context')
  const title = container.querySelector('.review-document-title')
  const description = container.querySelector('.review-document-description')
  const synced = container.querySelector('.review-document-synced')
  const content = container.querySelector('.review-document-content')
  const titleStyle = title === null ? null : getComputedStyle(title)
  const titleRange = document.createRange()
  if (title !== null) titleRange.selectNodeContents(title)
  const syncedIcon = synced?.querySelector('svg')
  const headingLayout = {
    paddingTop: header === null ? null : getComputedStyle(header).paddingTop,
    paddingBottom:
      header === null ? null : getComputedStyle(header).paddingBottom,
    contextFontSize:
      context === null ? null : getComputedStyle(context).fontSize,
    contextPaddingInline:
      context === null
        ? null
        : `${getComputedStyle(context).paddingLeft} ${getComputedStyle(context).paddingRight}`,
    titleFontSize: titleStyle?.fontSize ?? null,
    titlePaddingInline:
      title === null
        ? null
        : `${getComputedStyle(title).paddingLeft} ${getComputedStyle(title).paddingRight}`,
    titleFits: title === null ? null : title.scrollWidth <= title.clientWidth,
    titleWraps: title === null ? null : titleRange.getClientRects().length > 1,
    descriptionFontSize:
      description === null ? null : getComputedStyle(description).fontSize,
    descriptionOverflowWrap:
      description === null ? null : getComputedStyle(description).overflowWrap,
    synced: {
      insideHeader: synced?.parentElement === header,
      lastInHeader:
        synced?.parentElement === header && header?.lastElementChild === synced,
      insideContent: content?.contains(synced) ?? false,
      fontSize: synced === null ? null : getComputedStyle(synced).fontSize,
      paddingInline:
        synced === null
          ? null
          : `${getComputedStyle(synced).paddingLeft} ${getComputedStyle(synced).paddingRight}`,
      paddingTop: synced === null ? null : getComputedStyle(synced).paddingTop,
      role: synced?.getAttribute('role'),
      borderBottomWidth:
        synced === null ? null : getComputedStyle(synced).borderBottomWidth,
      icon: {
        hiddenFromAssistiveTechnology: syncedIcon?.getAttribute('aria-hidden'),
        width: syncedIcon?.getAttribute('width'),
        strokeWidth: syncedIcon?.getAttribute('stroke-width'),
      },
    },
  }
  cleanup()

  render('reedit')
  const reeditHeader = container.querySelector('.review-document-header')
  const noticesList = Array.from(
    container.querySelectorAll('.review-document-navigation-notices'),
  )
  const notices = noticesList[0] ?? null
  const band = container.querySelector('.review-document-conflict-band')
  const previousEdits = container.querySelector(
    '.review-document-previous-edits',
  )
  const reeditContent = container.querySelector('.review-document-content')
  const result = {
    heading: headingLayout,
    notices: {
      count: noticesList.length,
      adjacentToHeader:
        reeditHeader !== null &&
        notices !== null &&
        reeditHeader.getBoundingClientRect().bottom ===
          notices.getBoundingClientRect().top,
      bothOutsideHeader:
        notices !== null &&
        reeditHeader !== null &&
        !reeditHeader.contains(notices) &&
        band?.parentElement === notices &&
        previousEdits?.parentElement === notices,
      bandBeforePreviousEdits:
        band !== null &&
        previousEdits !== null &&
        (band.compareDocumentPosition(previousEdits) &
          Node.DOCUMENT_POSITION_FOLLOWING) !==
          0,
      outsideContent: !(reeditContent?.contains(notices) ?? false),
    },
  }
  cleanup()
  return result
}

it.each([
  { name: 'desktop', size: 'desktop' as const },
  { name: 'phone', size: 'phone' as const },
])('matches draft heading layout on $name', ({ size }) => {
  const fontSize = size === 'phone' ? '12.5px' : '12px'
  const titleFontSize = size === 'phone' ? '16px' : '15px'
  const horizontalPadding = size === 'phone' ? '16px 16px' : '24px 24px'
  expect(captureReviewDocumentHeadingLayout(size)).toEqual({
    heading: {
      paddingTop: '10px',
      paddingBottom: '12px',
      contextFontSize: fontSize,
      contextPaddingInline: horizontalPadding,
      titleFontSize,
      titlePaddingInline: '0px 0px',
      titleFits: true,
      titleWraps: true,
      descriptionFontSize: fontSize,
      descriptionOverflowWrap: 'anywhere',
      synced: {
        insideHeader: true,
        lastInHeader: true,
        insideContent: false,
        fontSize,
        paddingInline: horizontalPadding,
        paddingTop: '0px',
        role: 'status',
        borderBottomWidth: '0px',
        icon: {
          hiddenFromAssistiveTechnology: 'true',
          width: '12',
          strokeWidth: '2.25',
        },
      },
    },
    notices: {
      count: 1,
      adjacentToHeader: true,
      bothOutsideHeader: true,
      bandBeforePreviousEdits: true,
      outsideContent: true,
    },
  })
})

it('posts an issue comment through its action button and preserves Send back', async () => {
  const summary = {
    id: 'fixture-issue-comment',
    kind: 'issue_comment' as const,
    target: { repository: 'sample-owner/sample-repository', issueNumber: 42 },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ submit: false }}
        body="Fixture comment"
        isMobile
        onSubmit={(action) => directActions.push(action)}
        onFinish={() => directActions.push('send_back')}
      />,
    ),
  )

  await act(async () => {
    await page.getByRole('button', { name: 'Post comment' }).click()
  })
  const snapshot = () => ({
    buttons: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.review-document-direct-button-row button',
      ),
      (button) => ({
        label: button.textContent,
        disabled: button.disabled,
        primary: button.classList.contains('review-document-finish'),
      }),
    ),
    metadata: container.querySelector('.review-document-frontmatter'),
    help: container.querySelector('.review-document-direct-help')?.textContent,
    actions: directActions,
  })
  expect(snapshot()).toEqual({
    buttons: [
      { label: 'Save', disabled: false, primary: false },
      { label: 'Send back', disabled: false, primary: false },
      { label: 'Post comment', disabled: false, primary: true },
    ],
    metadata: null,
    help: 'Post comment posts it to #42 right away. Send back returns your edits to the session.',
    actions: ['post_comment'],
  })
})

const comparedDocument = {
  id: 'fixture-compared-draft',
  revision: 'fixture-revision',
  body: 'Example draft body',
  frontmatter: {},
}

const plainDraft: ReviewDocumentSummary = {
  id: 'fixture-plain-draft',
  kind: 'draft',
  target: { path: 'docs/sample-notes.md' },
  canSave: true,
  canFinish: true,
}

it.each([
  {
    name: 'a plain draft',
    props: { summary: plainDraft },
    expected: {
      row: ['Save', 'Unsaved changes', 'Finish'],
      help: 'Finish saves and closes the editor. The session reads the file again.',
    },
  },
  {
    name: 'a document of unknown kind',
    props: {},
    expected: { row: ['Save', 'Unsaved changes', 'Finish'], help: null },
  },
  {
    name: 'a plain draft in Compare',
    props: {
      summary: plainDraft,
      conflict: 'compare' as const,
      baseDocument: comparedDocument,
      latestDocument: comparedDocument,
    },
    expected: { row: [], help: null },
  },
])(
  'shows the expected buttons and Finish explanation for $name',
  ({ props, expected }) => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentPanel
          {...props}
          frontmatter={{}}
          body="Example draft body"
          unsavedChanges
        />,
      ),
    )

    const snapshot = () => ({
      row: Array.from(
        container.querySelectorAll('.review-document-direct-button-row > *'),
        (element) => element.textContent,
      ),
      help:
        container.querySelector('.review-document-direct-help')?.textContent ??
        null,
    })

    expect(snapshot()).toEqual(expected)
  },
)

const commentDraft: ReviewDocumentSummary = {
  id: 'fixture-comment-draft',
  kind: 'issue_comment',
  target: { repository: 'sample-owner/sample-repository', issueNumber: 42 },
  canSave: true,
  canFinish: true,
}

it.each([
  { name: 'a plain draft on a phone', size: 'phone', summary: plainDraft },
  { name: 'a comment draft on a phone', size: 'phone', summary: commentDraft },
  { name: 'a plain draft on a PC', size: 'desktop', summary: plainDraft },
  { name: 'a comment draft on a PC', size: 'desktop', summary: commentDraft },
])(
  'puts Save at the left edge and saves from it for $name',
  async ({ size, summary }) => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <div
          className="session-review-panel"
          data-size={size}
          style={{
            width: size === 'phone' ? '390px' : '640px',
            height: '844px',
            display: 'flex',
          }}
        >
          <ReviewDocumentPanel
            summary={summary}
            frontmatter={{}}
            body="Example draft body"
            isMobile={size === 'phone'}
            onSave={() => directActions.push('save')}
          />
        </div>,
      ),
    )

    await act(async () => {
      await page.getByRole('button', { name: 'Save' }).click()
    })

    const layout = () => {
      const help = container
        .querySelector('.review-document-direct-help')
        ?.getBoundingClientRect()
      const buttons = Array.from(
        container.querySelectorAll('.review-document-direct-button-row button'),
      )
      const [save, next] = buttons.map((button) =>
        button.getBoundingClientRect(),
      )
      const last = buttons.at(-1)?.getBoundingClientRect()
      const saveButton = buttons[0]
      return help === undefined ||
        save === undefined ||
        next === undefined ||
        last === undefined ||
        saveButton === undefined
        ? null
        : {
            saveLeft: Math.round(save.left - help.left),
            saveFlexGrow: getComputedStyle(saveButton).flexGrow,
            lastRight: Math.round(help.right - last.right),
            nextFollowsSave: Math.round(next.left - save.right) === 8,
            actions: directActions,
          }
    }

    expect(layout()).toEqual({
      saveLeft: 0,
      saveFlexGrow: '0',
      lastRight: 0,
      nextFollowsSave: size === 'phone',
      actions: ['save'],
    })
  },
)

it('keeps Finish at the right edge when an error wraps the row on a PC', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <div
        className="session-review-panel"
        data-size="desktop"
        style={{ width: '640px', height: '900px', display: 'flex' }}
      >
        <ReviewDocumentPanel
          summary={plainDraft}
          frontmatter={{}}
          body="Example draft body"
          status="error"
          error="This draft changed since you opened it. Your edits are still here; copy them before reloading to see the latest version."
        />
      </div>,
    ),
  )

  const layout = () => {
    const help = container
      .querySelector('.review-document-direct-help')
      ?.getBoundingClientRect()
    const save = container
      .querySelector('.review-document-save')
      ?.getBoundingClientRect()
    const finish = container
      .querySelector('.review-document-finish')
      ?.getBoundingClientRect()
    return help === undefined || save === undefined || finish === undefined
      ? null
      : {
          wrapped: finish.top >= save.bottom,
          finishRight: Math.round(help.right - finish.right),
        }
  }

  expect(layout()).toEqual({ wrapped: true, finishRight: 0 })
})

it('shows a save conflict error in the desktop direct action footer', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <div
        className="session-review-panel"
        data-size="desktop"
        style={{ width: '640px', height: '900px', display: 'flex' }}
      >
        <ReviewDocumentPanel
          summary={{
            id: 'fixture-issue-comment',
            kind: 'issue_comment',
            target: {
              repository: 'sample-owner/sample-repository',
              issueNumber: 73,
            },
            canSave: true,
            canFinish: true,
          }}
          frontmatter={{ submit: false }}
          body="Example draft body"
          status="error"
          error="This draft changed since you opened it. Your edits are still here; copy them before reloading to see the latest version."
        />
      </div>,
    ),
  )

  const saveConflict = container.querySelector(
    '.review-document-actions [role="alert"]',
  )
  expect(saveConflict?.textContent ?? null).toEqual(
    'This draft changed since you opened it. Your edits are still here; copy them before reloading to see the latest version.',
  )
})

it.each([
  {
    name: 'review replies',
    kind: 'review_replies' as const,
    target: { pullRequestNumber: 42, threadCount: 2 },
    label: 'Post replies',
    action: 'post_replies',
  },
  {
    name: 'an issue body',
    kind: 'issue_body' as const,
    target: { repository: 'sample-owner/sample-repository', issueNumber: 42 },
    label: 'Update issue',
    action: 'update_issue',
  },
])('submits the selected action for $name', async (testCase) => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-review-document',
          kind: testCase.kind,
          target: testCase.target,
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{ submit: false }}
        body="Example draft body"
        isMobile
        onSubmit={(action) => directActions.push(action)}
      />,
    ),
  )

  await act(async () => {
    await page.getByRole('button', { name: testCase.label }).click()
  })

  expect(directActions).toEqual([testCase.action])
})

it('routes the English-repo PR draft through translation before creation', async () => {
  const summary = {
    id: 'fixture-pr-draft',
    kind: 'pr_draft' as const,
    target: {
      repository: 'sample-owner/sample-repository',
      branch: 'feature/example',
    },
    canSave: true,
    canFinish: true,
  }
  const onApproveForTranslation = vi.fn(() =>
    directActions.push('approve_for_translation'),
  )
  const onSubmit = vi.fn((action: string) => directActions.push(action))
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{
          title: '再送の上限を変える',
          steps: { 'ready-for-translation': false, submit: false },
        }}
        body="日本語の PR draft"
        onApproveForTranslation={onApproveForTranslation}
        onSubmit={onSubmit}
      />,
    ),
  )

  await act(async () => {
    await page.getByRole('button', { name: 'Approve for translation' }).click()
  })
  const snapshot = () => ({
    stages: Array.from(
      container.querySelectorAll('.review-document-pr-stages li'),
      (stage) => ({
        label: stage.textContent,
        current: stage.getAttribute('aria-current'),
      }),
    ),
    primary: container.querySelector('.review-document-finish')?.textContent,
    callbacks: {
      translation: onApproveForTranslation.mock.calls.length,
      submit: onSubmit.mock.calls.length,
      actions: directActions,
    },
  })
  expect(snapshot()).toEqual({
    stages: [
      { label: '1Review—', current: 'step' },
      { label: '2Translate—', current: 'false' },
      { label: '3Create PR—', current: 'false' },
    ],
    primary: 'Approve for translation',
    callbacks: {
      translation: 1,
      submit: 0,
      actions: ['approve_for_translation'],
    },
  })
})

it('shows Create PR at the final stage after an English translation', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-pr-draft',
          kind: 'pr_draft',
          target: {
            repository: 'sample-owner/sample-repository',
            branch: 'feature/example',
          },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{
          title: 'Make the retry limit configurable',
          steps: { 'ready-for-translation': false, submit: false },
        }}
        body="The retry limit is configurable."
        onSubmit={(action) => directActions.push(action)}
      />,
    ),
  )

  await act(async () => {
    await page.getByRole('button', { name: 'Create PR' }).click()
  })
  const snapshot = () => ({
    stageLabels: Array.from(
      container.querySelectorAll('.review-document-pr-stages li'),
      (stage) => stage.textContent,
    ),
    primary: container.querySelector('.review-document-finish')?.textContent,
    actions: directActions,
  })
  expect(snapshot()).toEqual({
    stageLabels: ['✓Review—', '✓Translate—', '3Create PR—'],
    primary: 'Create PR',
    actions: ['create_pr'],
  })
})

it('shows Update PR with its number and explanation for an existing pull request', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-pr-draft',
          kind: 'pr_draft',
          target: {
            repository: 'sample-owner/sample-repository',
            branch: 'feature/example',
            pullRequestNumber: 73,
          },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{
          title: 'Make the retry limit configurable',
          steps: { 'ready-for-translation': false, submit: false },
        }}
        body="Make the retry limit configurable."
        onSubmit={(action) => directActions.push(action)}
      />,
    ),
  )

  await act(async () => {
    await page.getByRole('button', { name: 'Update PR #73' }).click()
  })

  const snapshot = () => ({
    stageLabels: Array.from(
      container.querySelectorAll('.review-document-pr-stages li'),
      (stage) => stage.textContent,
    ),
    primary: container.querySelector('.review-document-finish')?.textContent,
    help: container.querySelector('.review-document-direct-help')?.textContent,
    actions: directActions,
  })
  expect(snapshot()).toEqual({
    stageLabels: ['✓Review—', '✓Translate—', '3Update PR #73—'],
    primary: 'Update PR #73',
    help: 'Update PR #73 updates the existing PR on sample-owner/sample-repository right away. Send back returns your edits to the session.',
    actions: ['create_pr'],
  })
})

it('names the existing pull request in the translation-stage explanation', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-pr-draft',
          kind: 'pr_draft',
          target: {
            repository: 'sample-owner/sample-repository',
            branch: 'feature/example',
            pullRequestNumber: 73,
          },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{
          title: '再送上限を設定',
          steps: { 'ready-for-translation': false, submit: false },
        }}
        body="再送上限を変更できるようにします。"
        onSubmit={(action) => directActions.push(action)}
      />,
    ),
  )

  const snapshot = () => ({
    stages: Array.from(
      container.querySelectorAll('.review-document-pr-stages li'),
      (stage) => stage.textContent,
    ),
    primary: container.querySelector('.review-document-finish')?.textContent,
    help: container.querySelector('.review-document-direct-help')?.textContent,
  })
  expect(snapshot()).toEqual({
    stages: ['1Review—', '2Translate—', '3Update PR #73—'],
    primary: 'Approve for translation',
    help: 'The session translates the title and body to English right away. You review the English draft next, then update PR #73.',
  })
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  restoreClipboard?.()
  restoreClipboard = null
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

function EditViewHarness({
  size,
  initialBody,
  summary,
}: {
  size: 'desktop' | 'phone'
  initialBody: string
  summary?: ReviewDocumentSummary
}) {
  const [body, setBody] = useState(initialBody)

  return (
    <div
      className="session-review-panel"
      data-size={size}
      style={{ width: '800px', height: '400px', display: 'flex' }}
    >
      <ReviewDocumentPanel
        {...(summary === undefined ? {} : { summary })}
        frontmatter={null}
        body={body}
        view="edit"
        isMobile={size === 'phone'}
        onBodyChange={setBody}
      />
    </div>
  )
}

it.each([
  {
    size: 'desktop' as const,
    columns: [
      { display: 'flex', width: 364 },
      { display: 'block', width: 364 },
    ],
  },
  {
    size: 'phone' as const,
    columns: [
      { display: 'flex', width: 768 },
      { display: 'none', width: 0 },
    ],
  },
])(
  'lays out the $size editor and preview, reflecting typed text',
  async ({ size, columns }) => {
    await page.viewport(1280, 800)
    root = createRoot(container)
    act(() =>
      root?.render(<EditViewHarness size={size} initialBody="Fixture body." />),
    )
    act(() => {
      replaceDraftBody(container, 'Typed body.')
    })

    const snapshot = () => ({
      columns: [
        queryRequiredElement('.review-document-edit-column'),
        queryRequiredElement('.review-document-preview-column'),
      ].map((column) => ({
        display: getComputedStyle(column).display,
        width: column.getBoundingClientRect().width,
      })),
      preview: queryRequiredElement('.review-document-preview-column')
        .textContent,
    })

    expect(snapshot()).toEqual({ columns, preview: 'Typed body.' })
  },
)

it('keeps the editor scroll position when the preview beside it changes the body', async () => {
  await page.viewport(1280, 800)
  const reply = Array.from(
    { length: 60 },
    (_, index) => `Fixture paragraph ${String(index + 1)}`,
  ).join('\n\n')
  root = createRoot(container)
  act(() =>
    root?.render(
      <EditViewHarness
        size="desktop"
        summary={{
          id: 'fixture-review-replies',
          kind: 'review_replies',
          target: { repository: 'example/web-app', pullRequestNumber: 2049 },
          canSave: true,
          canFinish: true,
        }}
        initialBody={`<!-- thread: THREAD_sample_1 path: src/sample.rs:15 author: @sample-reviewer -->
- [ ] resolve
<!-- diff -->
\`\`\`diff
@@ -15 +15 @@
 fn sample() {}
\`\`\`
<!-- /diff -->
${reply}`}
      />,
    ),
  )
  const nextFrame = () =>
    new Promise((resolve) => window.requestAnimationFrame(resolve))
  const scroller = queryRequiredElement('.review-document-editor .cm-scroller')
  const preview = queryRequiredElement('.review-document-preview-column')
  // CodeMirror shifts scrollTop when its first measure replaces estimated line
  // heights, so scroll only after that frame
  await act(async () => {
    await nextFrame()
    await nextFrame()
  })
  await act(async () => {
    scroller.scrollTop = 200
    await nextFrame()
    await nextFrame()
  })
  const previewScrollTop = preview.scrollTop
  const scrollTopBeforeClick = Math.round(scroller.scrollTop)
  await act(async () => {
    await userEvent.click(
      queryRequiredElement(
        '.review-document-preview-column input[type="checkbox"]',
      ),
    )
    await nextFrame()
    await nextFrame()
  })

  const snapshot = () => ({
    previewScrollTop,
    editorWasScrolled: scrollTopBeforeClick > 0,
    editorScrollTop: Math.round(scroller.scrollTop),
    resolveLine: EditorView.findFromDOM(
      queryRequiredElement('.review-document-editor .cm-content'),
    )?.state.doc.line(2).text,
  })

  expect(snapshot()).toEqual({
    previewScrollTop: 0,
    editorWasScrolled: true,
    editorScrollTop: scrollTopBeforeClick,
    resolveLine: '- [x] resolve',
  })
})

it('reports a body with CRLF line endings back with LF line endings', () => {
  const onBodyChange = vi.fn()
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        frontmatter={null}
        body={'First line.\r\nSecond line.'}
        onBodyChange={onBodyChange}
      />,
    ),
  )

  expect(onBodyChange.mock.calls).toEqual([['First line.\nSecond line.']])
})

it('edits typed fields and the mobile Markdown editor before saving or finishing', async () => {
  const markdownBody = Array.from(
    { length: 80 },
    (_, index) => `Fixture line ${String(index + 1)}`,
  ).join('\n')
  await page.viewport(390, 844)
  root = createRoot(container)
  act(() => root?.render(<ReviewDocumentHarness />))

  await act(async () => {
    await page.getByRole('textbox', { name: 'title' }).fill('Edited title')
    await page.getByRole('checkbox', { name: 'enabled' }).click()
    await page.getByRole('textbox', { name: 'attempts' }).fill('4')
    await page.getByRole('textbox', { name: 'Item 1' }).fill('first edited')
    await page.getByRole('textbox', { name: 'limit' }).fill('5')
    await page.getByRole('checkbox', { name: 'notify' }).click()
    await page.getByRole('button', { name: 'Edit' }).click()
  })
  act(() => {
    replaceDraftBody(container, markdownBody)
  })
  const editorContent = container.querySelector('.cm-content')
  const range = document.createRange()
  if (editorContent !== null) range.selectNodeContents(editorContent)
  const selection = window.getSelection()
  const scroller = container.querySelector<HTMLElement>('.cm-scroller')
  let selectedBody: string | undefined
  act(() => {
    selection?.removeAllRanges()
    if (editorContent !== null) selection?.addRange(range)
    selectedBody = selection?.toString()
    if (scroller !== null) scroller.scrollTop = 1000
  })
  const scrollState =
    scroller === null
      ? null
      : {
          overflow: getComputedStyle(scroller).overflow,
          canScroll: scroller.scrollHeight > scroller.clientHeight,
          movedToEnd: scroller.scrollTop > 0,
        }
  await act(async () => {
    await page.getByRole('button', { name: 'Preview' }).click()
  })
  const editColumn = container.querySelector('.review-document-edit-column')
  const previewColumn = container.querySelector(
    '.review-document-preview-column',
  )
  const input = container.querySelector<HTMLInputElement>(
    '.review-document-input',
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Save' }).click()
    await page.getByRole('button', { name: 'Finish' }).click()
  })

  const snapshot = () => ({
    snapshots: actionSnapshots,
    view: container
      .querySelector('.review-document-panel')
      ?.getAttribute('data-view'),
    contentEditable: container
      .querySelector('.review-document-editor .cm-content')
      ?.getAttribute('contenteditable'),
    mobileColumns: [
      editColumn === null ? null : getComputedStyle(editColumn).display,
      previewColumn === null ? null : getComputedStyle(previewColumn).display,
    ],
    mobileInputSize: input === null ? null : getComputedStyle(input).fontSize,
    selectedBody,
    scrollState,
  })

  expect(snapshot()).toEqual({
    snapshots: [
      {
        action: 'save',
        frontmatter: {
          title: 'Edited title',
          enabled: true,
          attempts: 4,
          labels: ['first edited', 'second'],
          retry: { limit: 5, notify: true },
        },
        body: markdownBody,
      },
      {
        action: 'finish',
        frontmatter: {
          title: 'Edited title',
          enabled: true,
          attempts: 4,
          labels: ['first edited', 'second'],
          retry: { limit: 5, notify: true },
        },
        body: markdownBody,
      },
    ],
    view: 'preview',
    contentEditable: 'true',
    mobileColumns: ['none', 'block'],
    mobileInputSize: '16px',
    selectedBody: markdownBody,
    scrollState: {
      overflow: 'auto',
      canScroll: true,
      movedToEnd: true,
    },
  })
})

it('shows the unsaved state before the review actions', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        frontmatter={{ title: 'Fixture title' }}
        body="Fixture body."
        unsavedChanges
      />,
    ),
  )

  expect(container.querySelector('.review-document-status')?.textContent).toBe(
    'Unsaved changes',
  )
})

it.each([
  {
    name: 'an issue comment',
    kind: 'issue_comment' as const,
    target: {
      repository: 'example/web-app',
      issueNumber: 412,
      title: 'Delivery checks fail on the fourth attempt',
    },
    expected: {
      kind: 'Issue comment',
      target: 'example/web-app #412',
      title: '#412 Delivery checks fail on the fourth attempt',
      description: 'New comment on this issue',
    },
  },
  {
    name: 'an existing issue',
    kind: 'issue_body' as const,
    target: {
      repository: 'example/web-app',
      issueNumber: 412,
      title: 'Delivery checks fail on the fourth attempt',
    },
    expected: {
      kind: 'Issue',
      target: 'example/web-app #412',
      title: undefined,
      description: 'Edit this issue',
    },
  },
  {
    name: 'a new issue draft',
    kind: 'draft' as const,
    target: { repository: 'example/web-app' },
    expected: {
      kind: 'New issue',
      target: 'example/web-app',
      title: undefined,
      description: undefined,
    },
  },
])('shows the heading of $name', ({ kind, target, expected }) => {
  const summary = {
    id: 'fixture-heading',
    kind,
    target,
    startedAt: Date.now() - 180_000,
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ title: 'Limit delivery retries' }}
        body="Fixture body."
      />,
    ),
  )

  const snapshot = () => ({
    kind: container.querySelector('.review-document-kind')?.textContent,
    target: container.querySelector('.review-document-target')?.textContent,
    title: container.querySelector('.review-document-title')?.textContent,
    description: container.querySelector('.review-document-description')
      ?.textContent,
    opened: container.querySelector('.review-document-opened')?.textContent,
  })

  expect(snapshot()).toEqual({
    ...expected,
    opened: 'Opened 3m ago',
  })
})

it('shows only the description in an existing issue heading in Compare', () => {
  const summary = {
    id: 'fixture-issue-body-compare',
    kind: 'issue_body' as const,
    target: {
      repository: 'sample-owner/sample-repo',
      issueNumber: 42,
      title: 'Sample issue title',
    },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ title: 'Sample issue title', labels: ['sample-label'] }}
        body="Sample issue body."
        conflict="compare"
        baseDocument={{
          id: 'fixture-base',
          revision: 'fixture-base-revision',
          body: 'Previous issue body.',
          frontmatter: {},
        }}
        latestDocument={{
          id: 'fixture-latest',
          revision: 'fixture-latest-revision',
          body: 'Latest issue body.',
          frontmatter: {},
        }}
      />,
    ),
  )

  const snapshot = () => ({
    kind: container.querySelector('.review-document-kind')?.textContent,
    target: container.querySelector('.review-document-target')?.textContent,
    title: container.querySelector('.review-document-title')?.textContent,
    description: container.querySelector('.review-document-description')
      ?.textContent,
  })

  expect(snapshot()).toEqual({
    kind: 'Issue',
    target: 'sample-owner/sample-repo #42',
    title: undefined,
    description: 'Edit this issue',
  })
})

it('updates the opened time from the shared minute clock', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const intervalSpy = vi.spyOn(window, 'setInterval')
  const summary = {
    id: 'fixture-issue-comment',
    kind: 'issue_comment' as const,
    target: { repository: 'example/web-app', issueNumber: 412 },
    startedAt: Date.now() - 59_000,
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{}}
        body="Fixture comment"
      />,
    ),
  )
  const before =
    container.querySelector('.review-document-opened')?.textContent ?? null

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const snapshot = () => ({
    before,
    after:
      container.querySelector('.review-document-opened')?.textContent ?? null,
    intervalCount: intervalSpy.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    before: 'Opened just now',
    after: 'Opened 1m ago',
    intervalCount: 1,
  })
})

it('shows no time in the heading of a draft without an opened time', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-issue-comment',
          kind: 'issue_comment',
          target: { repository: 'example/web-app', issueNumber: 412 },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{}}
        body="Fixture comment"
      />,
    ),
  )

  expect(
    container.querySelector('.review-document-heading-context')?.textContent,
  ).toBe('Issue commentexample/web-app #412')
})

it('shows issue fields as typed metadata before the Markdown body', () => {
  const summary = {
    id: 'fixture-issue-body',
    kind: 'issue_body' as const,
    target: {
      repository: 'example/web-app',
      issueNumber: 412,
      title: 'Delivery checks fail on the fourth attempt',
    },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        relatedIssueTitles={{
          'example/web-app#390': 'Retry notifications after a delivery failure',
          'example/web-app#413': 'Retry pending notification deliveries',
        }}
        frontmatter={{
          title: 'Notifications stop after several deliveries',
          labels: ['bug', 'notifications'],
          assignees: ['sample-maintainer'],
          parentIssue: 'example/web-app#390',
          subIssues: ['example/web-app#413', 'example/web-app#414'],
          submit: false,
          readonly: { number: 412, author: 'sample-reporter' },
        }}
        body={`## Summary

The fourth notification is not delivered.`}
      />,
    ),
  )

  const fields = container.querySelector('.review-document-issue-fields')
  const fieldRow = (name: string) => {
    const label = [...(fields?.querySelectorAll('dt') ?? [])].find(
      (item) => item.textContent === name,
    )
    return label?.nextElementSibling
  }
  const parentRow = fieldRow('Parent issue')
  const parentLink = parentRow?.querySelector('a')
  const subIssueLinks = [
    ...(fields?.querySelectorAll(
      '.review-document-issue-sub-items .review-document-issue-reference-link',
    ) ?? []),
  ]
  const snapshot = () => ({
    title: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Issue title"]',
    )?.value,
    labels: [...(fields?.querySelectorAll('.review-document-issue-chip') ?? [])]
      .filter(
        (item) =>
          !item.classList.contains('review-document-issue-chip--assignee'),
      )
      .map((item) => item.textContent.replaceAll('×', '').trim()),
    assignees: [
      ...(fields?.querySelectorAll('.review-document-issue-chip--assignee') ??
        []),
    ].map((item) => ({
      initial: item.querySelector('span')?.textContent,
      name: item.textContent
        .replace(item.querySelector('span')?.textContent ?? '', '')
        .replaceAll('×', '')
        .trim(),
    })),
    parentIssue: parentLink?.textContent,
    parentIssueTitle: parentRow?.querySelector(
      '.review-document-issue-reference-title',
    )?.textContent,
    parentIssueHref: parentLink?.getAttribute('href'),
    parentIssueTarget: parentLink?.getAttribute('target'),
    parentIssueRel: parentLink?.getAttribute('rel'),
    setParentButton: parentRow?.querySelector(
      'button[aria-label="Set parent issue"]',
    )?.textContent,
    subIssues: subIssueLinks.map((item) => ({
      reference: item.textContent,
      title: item.parentElement?.querySelector(
        '.review-document-issue-reference-title',
      )?.textContent,
      href: item.getAttribute('href'),
      target: item.getAttribute('target'),
      rel: item.getAttribute('rel'),
    })),
    submit: container.querySelector('input[aria-label="submit"]') !== null,
    body: container.querySelector('.review-document-body')?.textContent,
  })

  expect(snapshot()).toEqual({
    title: 'Notifications stop after several deliveries',
    labels: ['bug', 'notifications'],
    assignees: [{ initial: 'S', name: 'sample-maintainer' }],
    parentIssue: 'example/web-app#390',
    parentIssueTitle: 'Retry notifications after a delivery failure',
    parentIssueHref: 'https://github.com/example/web-app/issues/390',
    parentIssueTarget: '_blank',
    parentIssueRel: 'noopener noreferrer',
    setParentButton: 'Set parent',
    subIssues: [
      {
        reference: 'example/web-app#413',
        title: 'Retry pending notification deliveries',
        href: 'https://github.com/example/web-app/issues/413',
        target: '_blank',
        rel: 'noopener noreferrer',
      },
      {
        reference: 'example/web-app#414',
        title: undefined,
        href: 'https://github.com/example/web-app/issues/414',
        target: '_blank',
        rel: 'noopener noreferrer',
      },
    ],
    submit: false,
    body: `Summary
The fourth notification is not delivered.`,
  })
})

it('keeps malformed issue references visible as plain text', () => {
  const summary = {
    id: 'fixture-issue-body-malformed-references',
    kind: 'issue_body' as const,
    target: {
      repository: 'example/web-app',
      issueNumber: 412,
      title: 'Delivery checks fail on the fourth attempt',
    },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{
          title: 'Notifications stop after several deliveries',
          labels: [],
          assignees: [],
          parentIssue: '__proto__',
          subIssues: ['malformed reference'],
          submit: false,
          readonly: { number: 412, author: 'sample-reporter' },
        }}
        relatedIssueTitles={{}}
        body="Issue description."
      />,
    ),
  )

  const fields = container.querySelector('.review-document-issue-fields')
  const fieldRow = (name: string) => {
    const label = [...(fields?.querySelectorAll('dt') ?? [])].find(
      (item) => item.textContent === name,
    )
    return label?.nextElementSibling
  }
  const parentRow = fieldRow('Parent issue')
  const parentReference = parentRow?.querySelector(
    '.review-document-issue-reference',
  )
  const subIssueReferences = [
    ...(fields?.querySelectorAll(
      '.review-document-issue-sub-items .review-document-issue-reference',
    ) ?? []),
  ]

  const snapshot = () => ({
    parentReference: {
      text: parentReference?.textContent.replace('×', '').trim(),
      tag: parentReference?.querySelector('code')?.tagName,
      link: parentReference?.querySelector('a')?.getAttribute('href'),
    },
    setParentButton: parentRow?.querySelector(
      'button[aria-label="Set parent issue"]',
    )?.textContent,
    subIssues: subIssueReferences.map((item) => ({
      text: item.textContent.replace('×', '').trim(),
      tag: item.querySelector('code')?.tagName,
      link: item.querySelector('a')?.getAttribute('href'),
    })),
  })

  expect(snapshot()).toEqual({
    parentReference: {
      text: '__proto__',
      tag: 'CODE',
      link: undefined,
    },
    setParentButton: 'Set parent',
    subIssues: [
      {
        text: 'malformed reference',
        tag: 'CODE',
        link: undefined,
      },
    ],
  })
})

it.each([
  {
    name: 'Preview shows editable metadata without a heading title',
    view: 'preview' as const,
    expected: {
      title: 'Sample issue title',
      labels: ['bug'],
      assignees: ['sample-maintainer'],
      parentIssue: 'sample-owner/sample-repo#42',
      subIssues: ['sample-owner/sample-repo#43'],
      editableControls: {
        title: true,
        labels: true,
        assignees: true,
        parentIssue: true,
        subIssues: true,
      },
      extraFrontmatter: undefined,
      submit: false,
    },
  },
  {
    name: 'Edit shows editable metadata without a submit field',
    view: 'edit' as const,
    expected: {
      title: 'Sample issue title',
      labels: ['bug'],
      assignees: ['sample-maintainer'],
      parentIssue: 'sample-owner/sample-repo#42',
      subIssues: ['sample-owner/sample-repo#43'],
      editableControls: {
        title: true,
        labels: true,
        assignees: true,
        parentIssue: true,
        subIssues: true,
      },
      extraFrontmatter: 'FRONTMATTER',
      submit: false,
    },
  },
])('renders a new issue draft where $name', ({ view, expected }) => {
  const summary = {
    id: 'fixture-new-issue-related-titles',
    kind: 'draft' as const,
    target: { repository: 'sample-owner/sample-repo' },
    canSave: true,
    canFinish: true,
  }
  const panelProps = {
    summary,
    relatedIssueTitles: {
      'sample-owner/sample-repo#42': 'Sample parent title',
      'sample-owner/sample-repo#43': 'Sample sub-issue title',
    },
    frontmatter: {
      title: 'Sample issue title',
      labels: ['bug'],
      assignees: ['sample-maintainer'],
      parentIssue: 'sample-owner/sample-repo#42',
      subIssues: ['sample-owner/sample-repo#43'],
      internalNote: 'Keep this on Edit only.',
      submit: false,
    },
    body: 'Sample issue body.',
  }
  root = createRoot(container)
  act(() => root?.render(<ReviewDocumentPanel {...panelProps} view={view} />))

  const fields = container.querySelector('.review-document-issue-fields')
  const issueField = (name: string) => {
    const label = [...(fields?.querySelectorAll('dt') ?? [])].find(
      (item) => item.textContent === name,
    )
    return label?.nextElementSibling
  }
  const snapshot = () => ({
    title: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Issue title"]',
    )?.value,
    labels: [
      ...(fields?.querySelectorAll(
        '.review-document-issue-chip:not(.review-document-issue-chip--assignee)',
      ) ?? []),
    ].map((chip) => chip.textContent.replace('×', '').trim()),
    assignees: [
      ...(fields?.querySelectorAll('.review-document-issue-chip--assignee') ??
        []),
    ].map((chip) =>
      chip.textContent
        .replace(chip.querySelector('span')?.textContent ?? '', '')
        .replace('×', '')
        .trim(),
    ),
    parentIssue: issueField('Parent issue')?.querySelector('a')?.textContent,
    subIssues: [
      ...(issueField('Sub-issues')?.querySelectorAll(
        '.review-document-issue-reference',
      ) ?? []),
    ].map((reference) => reference.querySelector('a')?.textContent),
    editableControls: {
      title:
        container.querySelector<HTMLTextAreaElement>(
          'textarea[aria-label="Issue title"]',
        )?.disabled === false,
      labels:
        fields?.querySelector<HTMLInputElement>('input[aria-label="Add label"]')
          ?.disabled === false,
      assignees:
        fields?.querySelector<HTMLButtonElement>(
          'button[aria-label="Add assignee"]',
        )?.disabled === false,
      parentIssue:
        fields?.querySelector<HTMLButtonElement>(
          'button[aria-label="Set parent issue"]',
        )?.disabled === false,
      subIssues:
        fields?.querySelector<HTMLButtonElement>(
          'button[aria-label="Add sub-issue"]',
        )?.disabled === false,
    },
    extraFrontmatter: container.querySelector(
      '.review-document-frontmatter:not(.review-document-issue-frontmatter) h2',
    )?.textContent,
    submit: container.querySelector('input[aria-label="submit"]') !== null,
  })

  expect(snapshot()).toEqual(expected)
})

it('hides a new issue title and metadata in Compare', () => {
  const summary = {
    id: 'fixture-new-issue-compare',
    kind: 'draft' as const,
    target: { repository: 'sample-owner/sample-repo' },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ title: 'Sample issue title', labels: ['bug'] }}
        body="Sample issue body."
        conflict="compare"
        baseDocument={{
          id: 'fixture-base',
          revision: 'fixture-base-revision',
          body: 'Previous body.',
          frontmatter: {},
        }}
        latestDocument={{
          id: 'fixture-latest',
          revision: 'fixture-latest-revision',
          body: 'Latest body.',
          frontmatter: {},
        }}
      />,
    ),
  )

  const snapshot = () => ({
    kind: container.querySelector('.review-document-kind')?.textContent,
    target: container.querySelector('.review-document-target')?.textContent,
    title: container.querySelector('.review-document-title'),
    metadata: container.querySelector('.review-document-issue-frontmatter'),
  })

  expect(snapshot()).toEqual({
    kind: 'New issue',
    target: 'sample-owner/sample-repo',
    title: null,
    metadata: null,
  })
})

it('shows an empty title field when a new issue draft has no title', () => {
  const summary = {
    id: 'fixture-new-issue-empty-title',
    kind: 'draft' as const,
    target: { repository: 'sample-owner/sample-repo' },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{
          labels: [],
          assignees: [],
          parentIssue: '',
          subIssues: [],
        }}
        body="Sample issue body."
      />,
    ),
  )

  const snapshot = () => ({
    kind: container.querySelector('.review-document-kind')?.textContent,
    target: container.querySelector('.review-document-target')?.textContent,
    heading: container.querySelector('.review-document-title'),
    titleValue: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Issue title"]',
    )?.value,
  })

  expect(snapshot()).toEqual({
    kind: 'New issue',
    target: 'sample-owner/sample-repo',
    heading: null,
    titleValue: '',
  })
})

it('saves pending issue metadata when Save is clicked', async () => {
  const savedFrontmatters: JsonValue[] = []
  const summary = {
    id: 'fixture-issue-body-pending-metadata',
    kind: 'issue_body' as const,
    target: {
      repository: 'example/web-app',
      issueNumber: 412,
    },
    canSave: true,
    canFinish: true,
  }

  function Harness() {
    const [frontmatter, setFrontmatter] = useState<JsonValue>({
      title: 'Fixture issue',
      labels: [],
      assignees: [],
      parentIssue: '',
      subIssues: [],
      submit: false,
      readonly: { number: 412, author: 'sample-reporter' },
    })
    const [body, setBody] = useState('Fixture issue body.')

    return (
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={frontmatter}
        body={body}
        onFrontmatterChange={setFrontmatter}
        onBodyChange={setBody}
        onSave={() => {
          savedFrontmatters.push(frontmatter)
        }}
      />
    )
  }

  await page.viewport(640, 900)
  root = createRoot(container)
  act(() => root?.render(<Harness />))
  await act(async () => {
    await page
      .getByRole('combobox', { name: 'Add label' })
      .fill('notifications')
    await page.getByRole('button', { name: 'Add assignee' }).click()
    await page
      .getByRole('textbox', { name: 'Add assignee' })
      .fill('sample-maintainer')
    await page.getByRole('button', { name: 'Add sub-issue' }).click()
    await page
      .getByRole('textbox', { name: 'Add sub-issue' })
      .fill('example/web-app#415')
    await page.getByRole('button', { name: 'Set parent issue' }).click()
    await page
      .getByRole('textbox', { name: 'Set parent issue' })
      .fill('example/web-app#390')
    await page.getByRole('button', { name: 'Save' }).click()
  })

  expect(savedFrontmatters).toEqual([
    {
      title: 'Fixture issue',
      labels: ['notifications'],
      assignees: ['sample-maintainer'],
      parentIssue: 'example/web-app#390',
      subIssues: ['example/web-app#415'],
      submit: false,
      readonly: { number: 412, author: 'sample-reporter' },
    },
  ])
})

const milestoneSummary: ReviewDocumentSummary = {
  id: 'fixture-issue-body-milestone',
  kind: 'issue_body',
  target: { repository: 'example/web-app', issueNumber: 412 },
  canSave: true,
  canFinish: true,
}

it.each(['preview', 'edit'] as const)(
  'shows the issue milestone in the only frontmatter section in %s',
  (view) => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentPanel
          summary={milestoneSummary}
          frontmatter={{ milestone: 'Quarterly maintenance', submit: false }}
          body="Fixture issue body."
          view={view}
        />,
      ),
    )

    const snapshot = () => ({
      sections: container.querySelectorAll('.review-document-frontmatter')
        .length,
      rows: Array.from(
        container.querySelectorAll('.review-document-issue-fields > dt'),
        (item) => item.textContent,
      ),
      milestone: container.querySelector<HTMLInputElement>(
        'input[aria-label="Milestone"]',
      )?.value,
    })

    expect(snapshot()).toEqual({
      sections: 1,
      rows: ['Labels', 'Assignees', 'Milestone', 'Parent issue', 'Sub-issues'],
      milestone: 'Quarterly maintenance',
    })
  },
)

it.each([
  {
    name: 'the draft cannot be saved',
    canSave: false,
    status: 'idle' as const,
  },
  {
    name: 'the draft is being saved',
    canSave: true,
    status: 'saving' as const,
  },
])('disables the empty milestone while $name', ({ canSave, status }) => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={milestoneSummary}
        frontmatter={{ submit: false }}
        body="Fixture issue body."
        canSave={canSave}
        status={status}
      />,
    ),
  )

  const milestone = container.querySelector<HTMLInputElement>(
    'input[aria-label="Milestone"]',
  )

  const snapshot = () => ({
    value: milestone?.value,
    placeholder: milestone?.placeholder,
    disabled: milestone?.disabled,
  })

  expect(snapshot()).toEqual({
    value: '',
    placeholder: 'No milestone',
    disabled: true,
  })
})

it('shows no milestone for a new issue draft', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness initialFrontmatter={{ submit: false }} />,
    ),
  )

  expect(
    Array.from(
      container.querySelectorAll('.review-document-issue-fields > dt'),
      (item) => item.textContent,
    ),
  ).toEqual(['Labels', 'Assignees', 'Parent issue', 'Sub-issues'])
})

/** Renders an editable existing issue and returns what each Save sends. */
function renderMilestoneEditor(initialMilestone: string | null) {
  const savedFrontmatter: JsonValue[] = []

  function Harness() {
    const [frontmatter, setFrontmatter] = useState<JsonValue>({
      milestone: initialMilestone,
      submit: false,
    })
    return (
      <ReviewDocumentPanel
        summary={milestoneSummary}
        frontmatter={frontmatter}
        body="Fixture issue body."
        onFrontmatterChange={setFrontmatter}
        onSave={() => savedFrontmatter.push(frontmatter)}
      />
    )
  }

  root = createRoot(container)
  act(() => root?.render(<Harness />))
  return savedFrontmatter
}

it.each([
  { name: 'a name', typed: 'Next release', milestone: 'Next release' },
  { name: 'nothing', typed: '', milestone: null },
  { name: 'only spaces', typed: '   ', milestone: null },
  {
    name: 'a padded name',
    typed: '  Next release  ',
    milestone: 'Next release',
  },
])('saves the milestone when $name is typed', async ({ typed, milestone }) => {
  const savedFrontmatter = renderMilestoneEditor('Quarterly maintenance')

  await act(async () => {
    await page.getByRole('textbox', { name: 'Milestone' }).fill(typed)
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Save' }).click()
  })

  expect(savedFrontmatter).toEqual([{ milestone, submit: false }])
})

it('keeps a typed space in the milestone until the field is left', async () => {
  const savedFrontmatter = renderMilestoneEditor(null)
  const input = queryRequiredElement('input[aria-label="Milestone"]')

  await act(async () => {
    await userEvent.type(input, 'Next release ')
  })
  const typedValue = container.querySelector<HTMLInputElement>(
    'input[aria-label="Milestone"]',
  )?.value
  await act(async () => {
    await page.getByRole('button', { name: 'Save' }).click()
  })

  const snapshot = () => ({ typedValue, savedFrontmatter })

  expect(snapshot()).toEqual({
    typedValue: 'Next release ',
    savedFrontmatter: [{ milestone: 'Next release', submit: false }],
  })
})

it('leaves a draft without a milestone unchanged when the field is only visited', async () => {
  const changes: JsonValue[] = []
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={milestoneSummary}
        frontmatter={{ submit: false }}
        body="Fixture issue body."
        onFrontmatterChange={(value) => changes.push(value)}
      />,
    ),
  )
  const input = queryRequiredElement('input[aria-label="Milestone"]')

  await act(async () => {
    await userEvent.click(input)
  })
  const focused = document.activeElement === input
  act(() => {
    input.blur()
  })

  const snapshot = () => ({ focused, changes })

  expect(snapshot()).toEqual({ focused: true, changes: [] })
})

const approvalDocumentCases: {
  name: string
  summary: ReviewDocumentSummary
  frontmatter: { [key: string]: JsonValue }
  sections: number
}[] = [
  {
    name: 'issue body',
    sections: 1,
    summary: {
      id: 'fixture-issue-body',
      kind: 'issue_body',
      target: { repository: 'example/mock-repo', issueNumber: 89 },
      canSave: true,
      canFinish: true,
    },
    frontmatter: {
      title: 'Fixture issue',
      labels: [],
      assignees: [],
      parentIssue: '',
      subIssues: [],
      submit: false,
      readonly: { number: 89, author: 'sample-reporter' },
    },
  },
  {
    name: 'review replies',
    sections: 0,
    summary: {
      id: 'fixture-review-replies',
      kind: 'review_replies',
      target: {
        repository: 'example/mock-repo',
        pullRequestNumber: 21,
        threadCount: 1,
      },
      canSave: true,
      canFinish: true,
    },
    frontmatter: { submit: false },
  },
]

it.each(approvalDocumentCases)(
  'hides the $name approval field and saves it unchanged',
  async ({ summary, frontmatter, sections }) => {
    const savedFrontmatter: JsonValue[] = []

    function Harness() {
      const [currentFrontmatter, setFrontmatter] =
        useState<JsonValue>(frontmatter)
      return (
        <ReviewDocumentPanel
          summary={summary}
          view="edit"
          frontmatter={currentFrontmatter}
          body="Fixture body."
          onFrontmatterChange={setFrontmatter}
          onSave={() => savedFrontmatter.push(currentFrontmatter)}
        />
      )
    }

    root = createRoot(container)
    act(() => root?.render(<Harness />))

    const renderedSections = container.querySelectorAll(
      '.review-document-frontmatter',
    ).length
    const submitFields = container.querySelectorAll(
      'input[aria-label="submit"]',
    ).length
    await act(async () => {
      await page.getByRole('button', { name: 'Save' }).click()
    })

    const snapshot = () => ({
      renderedSections,
      submitFields,
      savedFrontmatter,
    })

    expect(snapshot()).toEqual({
      renderedSections: sections,
      submitFields: 0,
      savedFrontmatter: [frontmatter],
    })
  },
)

it('adds issue metadata values and saves the full frontmatter', async () => {
  const savedFrontmatter: JsonValue[] = []
  const initialFrontmatter: JsonValue = {
    title: 'Fixture issue',
    labels: ['existing-label'],
    assignees: [],
    parentIssue: '',
    subIssues: [],
    submit: false,
    readonly: { number: 89, author: 'sample-reporter' },
  }
  const summary = {
    id: 'fixture-issue-body',
    kind: 'issue_body' as const,
    target: { repository: 'example/mock-repo', issueNumber: 89 },
    canSave: true,
    canFinish: true,
  }

  function Harness() {
    const [frontmatter, setFrontmatter] = useState(initialFrontmatter)
    return (
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={frontmatter}
        body="Fixture body."
        onFrontmatterChange={setFrontmatter}
        onSave={() => savedFrontmatter.push(frontmatter)}
      />
    )
  }

  root = createRoot(container)
  act(() => root?.render(<Harness />))

  await act(async () => {
    const label = page.getByRole('combobox', { name: 'Add label' })
    await label.fill('priority-label')
    await userEvent.keyboard('{Enter}')
    await page.getByRole('button', { name: 'Add assignee' }).click()
    const assignee = page.getByRole('textbox', { name: 'Add assignee' })
    await assignee.fill('sample-owner')
    await userEvent.keyboard('{Enter}')
    await page.getByRole('button', { name: 'Set parent issue' }).click()
    const parent = page.getByRole('textbox', { name: 'Set parent issue' })
    await parent.fill('example/mock-repo#80')
    await userEvent.keyboard('{Enter}')
    await page.getByRole('button', { name: 'Add sub-issue' }).click()
    const subIssue = page.getByRole('textbox', { name: 'Add sub-issue' })
    await subIssue.fill('example/mock-repo#90')
    await userEvent.keyboard('{Enter}')
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Save' }).click()
  })

  expect(savedFrontmatter).toEqual([
    {
      title: 'Fixture issue',
      labels: ['existing-label', 'priority-label'],
      assignees: ['sample-owner'],
      parentIssue: 'example/mock-repo#80',
      subIssues: ['example/mock-repo#90'],
      submit: false,
      readonly: { number: 89, author: 'sample-reporter' },
    },
  ])
})

it('updates parent issue using the issue frontmatter camelCase key', async () => {
  const summary = {
    id: 'fixture-issue-body',
    kind: 'issue_body' as const,
    target: { repository: 'example/web-app', issueNumber: 412 },
    canSave: true,
    canFinish: true,
  }
  const frontmatter: JsonValue = {
    title: 'Fixture title',
    labels: ['bug'],
    assignees: ['sample-maintainer'],
    parentIssue: 'example/web-app#390',
    subIssues: ['example/web-app#413'],
    submit: false,
    readonly: { number: 412, author: 'sample-reporter' },
  }
  const changes: JsonValue[] = []
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={frontmatter}
        body="Fixture body."
        onFrontmatterChange={(value) => changes.push(value)}
      />,
    ),
  )

  await act(async () => {
    await page.getByRole('button', { name: 'Clear parent issue' }).click()
  })

  expect(changes).toEqual([
    {
      title: 'Fixture title',
      labels: ['bug'],
      assignees: ['sample-maintainer'],
      parentIssue: null,
      subIssues: ['example/web-app#413'],
      submit: false,
      readonly: { number: 412, author: 'sample-reporter' },
    },
  ])
})

it('opens a sub-issue field after opening the parent issue field at desktop width', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: 'sample-owner/sample-repo#41',
          subIssues: [],
        }}
      />,
    ),
  )

  await act(async () => {
    await userEvent.click(
      queryRequiredElement('button[aria-label="Set parent issue"]'),
    )
    await userEvent.click(
      queryRequiredElement('button[aria-label="Add sub-issue"]'),
    )
  })

  const parentInputOpen =
    container.querySelector('input[aria-label="Set parent issue"]') !== null
  const subIssueInputOpen =
    container.querySelector('input[aria-label="Add sub-issue"]') !== null
  const snapshot = () => ({ parentInputOpen, subIssueInputOpen })
  expect(snapshot()).toEqual({
    parentInputOpen: false,
    subIssueInputOpen: true,
  })
})

it('commits a parent issue value while opening the sub-issue field', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: 'sample-owner/sample-repo#41',
          subIssues: [],
        }}
      />,
    ),
  )

  await act(async () => {
    await userEvent.click(
      queryRequiredElement('button[aria-label="Set parent issue"]'),
    )
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Set parent issue"]'),
      'sample-owner/sample-repo#42',
    )
    await userEvent.click(
      queryRequiredElement('button[aria-label="Add sub-issue"]'),
    )
  })

  const parentReference = container.querySelector(
    '.review-document-issue-parent a',
  )?.textContent
  const subIssueInputOpen =
    container.querySelector('input[aria-label="Add sub-issue"]') !== null
  const snapshot = () => ({ parentReference, subIssueInputOpen })
  expect(snapshot()).toEqual({
    parentReference: 'sample-owner/sample-repo#42',
    subIssueInputOpen: true,
  })
})

it('ignores a non-primary mouse down before the next click', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: 'sample-owner/sample-repo#41',
          subIssues: [],
        }}
      />,
    ),
  )

  await act(async () => {
    await userEvent.click(
      queryRequiredElement('button[aria-label="Set parent issue"]'),
    )
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Set parent issue"]'),
      'sample-owner/sample-repo#42',
    )
    queryRequiredElement('button[aria-label="Add sub-issue"]').dispatchEvent(
      new MouseEvent('mousedown', {
        bubbles: true,
        cancelable: true,
        button: 2,
      }),
    )
    await userEvent.click(
      queryRequiredElement('input[aria-label="Set parent issue"]'),
    )
  })

  const parentReference = container.querySelector(
    '.review-document-issue-parent a',
  )?.textContent
  const parentInputValue = container.querySelector<HTMLInputElement>(
    'input[aria-label="Set parent issue"]',
  )?.value
  const parentInputOpen = parentInputValue !== undefined
  const snapshot = () => ({
    parentReference,
    parentInputOpen,
    parentInputValue,
  })
  expect(snapshot()).toEqual({
    parentReference: 'sample-owner/sample-repo#41',
    parentInputOpen: true,
    parentInputValue: 'sample-owner/sample-repo#42',
  })
})

it('commits a label suggestion while opening the assignee field', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: '',
          subIssues: [],
        }}
      />,
    ),
  )

  await act(async () => {
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Add label"]'),
      'sample',
    )
    await userEvent.click(
      queryRequiredElement('button[aria-label="Add assignee"]'),
    )
  })

  const labelValues = issueLabelValues()
  const assigneeInputOpen =
    container.querySelector('input[aria-label="Add assignee"]') !== null
  const snapshot = () => ({ labelValues, assigneeInputOpen })
  expect(snapshot()).toEqual({
    labelValues: ['sample'],
    assigneeInputOpen: true,
  })
})

it('adds only the selected label suggestion', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: '',
          subIssues: [],
        }}
      />,
    ),
  )

  await act(async () => {
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Add label"]'),
      'sample',
    )
    await userEvent.click(
      queryRequiredElement('.review-document-label-suggestion'),
    )
  })

  const labelValues = issueLabelValues()
  const labelInputValue = container.querySelector<HTMLInputElement>(
    'input[aria-label="Add label"]',
  )?.value
  const suggestionOpen = container
    .querySelector<HTMLInputElement>('input[aria-label="Add label"]')
    ?.getAttribute('aria-expanded')
  const snapshot = () => ({ labelValues, labelInputValue, suggestionOpen })
  expect(snapshot()).toEqual({
    labelValues: ['sample-ops'],
    labelInputValue: '',
    suggestionOpen: 'false',
  })
})

it('commits a label when switching the body to Edit', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: '',
          subIssues: [],
        }}
        initialView="preview"
      />,
    ),
  )

  await act(async () => {
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Add label"]'),
      'sample',
    )
    await userEvent.click(
      queryRequiredElement('.review-document-view-toggle button:nth-child(2)'),
    )
  })

  const editSelected = container
    .querySelector('.review-document-view-toggle button:nth-child(2)')
    ?.getAttribute('aria-pressed')
  const labelValues = issueLabelValues()
  const labelInputValue = container.querySelector<HTMLInputElement>(
    'input[aria-label="Add label"]',
  )?.value
  const suggestionOpen = container
    .querySelector<HTMLInputElement>('input[aria-label="Add label"]')
    ?.getAttribute('aria-expanded')
  const snapshot = () => ({
    editSelected,
    labelValues,
    labelInputValue,
    suggestionOpen,
  })
  expect(snapshot()).toEqual({
    editSelected: 'true',
    labelValues: ['sample'],
    labelInputValue: '',
    suggestionOpen: 'false',
  })
})

it('commits a label while removing a sub-issue', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: '',
          subIssues: ['sample-owner/sample-repo#43'],
        }}
      />,
    ),
  )

  await act(async () => {
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Add label"]'),
      'sample',
    )
    await userEvent.click(
      queryRequiredElement(
        'button[aria-label="Remove sub-issue sample-owner/sample-repo#43"]',
      ),
    )
  })

  const subIssueCount = container.querySelectorAll(
    '.review-document-issue-sub-items .review-document-issue-reference',
  ).length
  const labelValues = issueLabelValues()
  const suggestionOpen = container
    .querySelector<HTMLInputElement>('input[aria-label="Add label"]')
    ?.getAttribute('aria-expanded')
  const snapshot = () => ({ subIssueCount, labelValues, suggestionOpen })
  expect(snapshot()).toEqual({
    subIssueCount: 0,
    labelValues: ['sample'],
    suggestionOpen: 'false',
  })
})

it('opens body details and commits a label', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: '',
          subIssues: [],
        }}
        initialView="preview"
        body={`<details>
<summary>Sample section</summary>

Sample body.

</details>`}
      />,
    ),
  )

  await act(async () => {
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Add label"]'),
      'sample',
    )
    await userEvent.click(
      queryRequiredElement(
        '.review-document-preview-column .markdown-details-summary',
      ),
    )
  })

  const detailsExpanded = container
    .querySelector('.review-document-preview-column .markdown-details-summary')
    ?.getAttribute('aria-expanded')
  const detailsBodyVisible =
    container.querySelector(
      '.review-document-preview-column .markdown-details-body',
    ) !== null
  const labelValues = issueLabelValues()
  const labelSuggestionsOpen = container
    .querySelector<HTMLInputElement>('input[aria-label="Add label"]')
    ?.getAttribute('aria-expanded')
  const snapshot = () => ({
    detailsExpanded,
    detailsBodyVisible,
    labelValues,
    labelSuggestionsOpen,
  })
  expect(snapshot()).toEqual({
    detailsExpanded: 'true',
    detailsBodyVisible: true,
    labelValues: ['sample'],
    labelSuggestionsOpen: 'false',
  })
})

it('opens a body web UI link and commits a label', async () => {
  const webUi = {
    name: 'Sample editor',
    url: 'https://example.test/editor/',
  }
  const openedLinks: { name: string; url: string; labels: string[] }[] = []
  root = createRoot(container)
  act(() =>
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[]}
        webUis={[webUi]}
        onOpenWebUi={(selectedWebUi, url) => {
          openedLinks.push({
            name: selectedWebUi.name,
            url,
            labels: issueLabelValues(),
          })
        }}
      >
        <IssueMetadataHarness
          initialFrontmatter={{
            title: 'Sample issue',
            labels: [],
            assignees: [],
            parentIssue: '',
            subIssues: [],
          }}
          initialView="preview"
          body="[Sample link](https://example.test/editor/page)"
        />
      </MarkdownSessionLinksProvider>,
    ),
  )

  await act(async () => {
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Add label"]'),
      'sample',
    )
    await userEvent.click(queryRequiredElement('.markdown-web-ui-link a'))
  })

  const labelValues = issueLabelValues()
  const suggestionOpen = container
    .querySelector<HTMLInputElement>('input[aria-label="Add label"]')
    ?.getAttribute('aria-expanded')
  const snapshot = () => ({ openedLinks, labelValues, suggestionOpen })
  expect(snapshot()).toEqual({
    openedLinks: [
      {
        name: 'Sample editor',
        url: 'https://example.test/editor/page',
        labels: ['sample'],
      },
    ],
    labelValues: ['sample'],
    suggestionOpen: 'false',
  })
})

it('commits a parent issue value when another control is clicked', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <IssueMetadataHarness
        initialFrontmatter={{
          title: 'Sample issue',
          labels: [],
          assignees: [],
          parentIssue: 'sample-owner/sample-repo#41',
          subIssues: [],
        }}
      />,
    ),
  )

  await act(async () => {
    await userEvent.click(
      queryRequiredElement('button[aria-label="Set parent issue"]'),
    )
    await userEvent.fill(
      queryRequiredElement('input[aria-label="Set parent issue"]'),
      'sample-owner/sample-repo#42',
    )
    await page.getByRole('button', { name: 'Preview' }).click()
  })

  const parentReference = container.querySelector(
    '.review-document-issue-parent a',
  )?.textContent
  const parentInputOpen =
    container.querySelector('input[aria-label="Set parent issue"]') !== null
  const snapshot = () => ({ parentReference, parentInputOpen })
  expect(snapshot()).toEqual({
    parentReference: 'sample-owner/sample-repo#42',
    parentInputOpen: false,
  })
})

it('shows an issue comment body without its file metadata', () => {
  const summary = {
    id: 'fixture-issue-comment',
    kind: 'issue_comment' as const,
    target: { repository: 'example/web-app', issueNumber: 412 },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={null}
        body={
          '<!-- author: sample-reviewer -->\n<!-- createdAt: 2026-11-24T02:40:00Z -->\n<!-- updatedAt: 2026-11-24T02:40:00Z -->\n<!-- id: comment-node -->\n<!-- databaseId: 506 -->\n\nCould we retry the pending delivery after a short delay?'
        }
      />,
    ),
  )

  const snapshot = () => ({
    metadataSections: container.querySelectorAll('.review-document-frontmatter')
      .length,
    commentHeaders: container.querySelectorAll(
      '.review-document-comment-header',
    ).length,
    timestamps: container.querySelectorAll('time').length,
    message: container.querySelector('.review-document-issue-comment-body')
      ?.textContent,
    rawMetadataVisible: container
      .querySelector('.review-document-preview-column')
      ?.textContent.includes('databaseId'),
  })

  expect(snapshot()).toEqual({
    metadataSections: 0,
    commentHeaders: 0,
    timestamps: 0,
    message: 'Could we retry the pending delivery after a short delay?',
    rawMetadataVisible: false,
  })
})

it('shows each review thread with its focused diff, reviewer comment, and actions', () => {
  const summary = {
    id: 'fixture-review-replies',
    kind: 'review_replies' as const,
    target: {
      repository: 'example/web-app',
      pullRequestNumber: 2049,
      threadCount: 2,
    },
    canSave: true,
    canFinish: true,
  }
  const body = `<!-- thread: THREAD_sample_1 path: src/notifications/delivery.rs:15 author: @sample-reviewer -->
- [ ] resolve
<!-- diff -->
\`\`\`diff
@@ -14,5 +14,6 @@
 fn deliver() {
-    send();
>+    retry_pending();
+    send();
 }
\`\`\`
<!-- /diff -->
<!-- comment: @sample-reviewer 2026-11-23T18:30:00Z -->
Please keep the original delivery attempt after retrying.
<!-- /comment -->
Retain the first send after the retry.

<!-- thread: THREAD_sample_2 path: src/notifications/retry.rs:40 author: @another-reviewer -->
- [x] resolve
<!-- diff -->
\`\`\`diff
@@ -39,3 +39,2 @@
 fn retry() {
>-    delay();
 }
\`\`\`
<!-- /diff -->
<!-- comment: @another-reviewer 2026-11-23T18:42:00Z -->
Please keep this delay configurable.
<!-- /comment -->`
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ submit: false }}
        body={body}
      />,
    ),
  )

  const snapshot = () => ({
    frontmatterSections: container.querySelectorAll(
      '.review-document-frontmatter',
    ).length,
    threads: [
      ...container.querySelectorAll<HTMLElement>('.review-document-thread'),
    ].map((thread) => ({
      path: thread.querySelector('.review-document-thread-path')?.textContent,
      resolved: thread.querySelector<HTMLInputElement>(
        '.review-document-thread-resolve input',
      )?.checked,
      diff: [...thread.querySelectorAll('.review-document-diff-line')].map(
        (line) => ({
          text: line.textContent,
          focused: line.classList.contains(
            'review-document-diff-line--focused',
          ),
        }),
      ),
      comments: [
        ...thread.querySelectorAll('.review-document-thread-comment-card'),
      ].map((comment) => ({
        author: comment.querySelector('strong')?.textContent,
        body: comment.querySelector('.review-document-thread-comment-body')
          ?.textContent,
      })),
      reply: thread.querySelector<HTMLTextAreaElement>(
        '.review-document-thread-reply textarea',
      )?.value,
    })),
  })

  expect(snapshot()).toEqual({
    frontmatterSections: 0,
    threads: [
      {
        path: 'src/notifications/delivery.rs:15',
        resolved: false,
        diff: [
          { text: '@@ -14,5 +14,6 @@', focused: false },
          { text: ' fn deliver() {', focused: false },
          { text: '-    send();', focused: false },
          { text: '+    retry_pending();', focused: true },
          { text: '+    send();', focused: false },
          { text: ' }', focused: false },
        ],
        comments: [
          {
            author: '@sample-reviewer',
            body: 'Please keep the original delivery attempt after retrying.',
          },
        ],
        reply: 'Retain the first send after the retry.',
      },
      {
        path: 'src/notifications/retry.rs:40',
        resolved: true,
        diff: [
          { text: '@@ -39,3 +39,2 @@', focused: false },
          { text: ' fn retry() {', focused: false },
          { text: '-    delay();', focused: true },
          { text: ' }', focused: false },
        ],
        comments: [
          {
            author: '@another-reviewer',
            body: 'Please keep this delay configurable.',
          },
        ],
        reply: '',
      },
    ],
  })
})

it('shows all PR review messages in order when there are no inline threads', () => {
  const summary = {
    id: 'fixture-review-summary',
    kind: 'review_replies' as const,
    target: {
      repository: 'example/web-app',
      pullRequestNumber: 2049,
      threadCount: 0,
    },
    canSave: true,
    canFinish: true,
  }
  const body = `<!-- reviews -->
<!-- review: @sample-reviewer state=COMMENTED 2026-11-24T00:00:00Z -->
The overall review needs a response.
<!-- /review -->
<!-- review: @another-reviewer state=COMMENTED 2026-11-24T00:01:00Z -->
A second reviewer requests a follow-up.
<!-- /review -->
<!-- /reviews -->`

  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ submit: false }}
        body={body}
      />,
    ),
  )

  const snapshot = () => ({
    threadCards: container.querySelectorAll('.review-document-thread').length,
    reviewMessages: Array.from(
      container.querySelectorAll('.review-document-body p'),
      (paragraph) => paragraph.textContent,
    ),
  })

  expect(snapshot()).toEqual({
    threadCards: 0,
    reviewMessages: [
      'The overall review needs a response.',
      'A second reviewer requests a follow-up.',
    ],
  })
})

it('updates a reply and resolve checkbox in the review threads draft', async () => {
  const savedBodies: string[] = []
  const summary = {
    id: 'fixture-review-replies',
    kind: 'review_replies' as const,
    target: {
      repository: 'example/web-app',
      pullRequestNumber: 2049,
      threadCount: 2,
    },
    canSave: true,
    canFinish: true,
  }
  const originalBody = `<!-- thread: THREAD_fixture_1 path: src/example.rs:9 author: @sample-reviewer -->
- [ ] resolve
<!-- diff -->
\`\`\`diff
@@ -8,3 +8,4 @@
 fn handle() {
+    retry();
 }
\`\`\`
<!-- /diff -->
<!-- comment: @sample-reviewer 2026-11-23T18:30:00Z -->
Keep this change small.
<!-- /comment -->
Retain the current behavior.

<!-- thread: THREAD_fixture_2 path: src/other.rs:20 author: @another-reviewer -->
- [ ] resolve
<!-- diff -->
\`\`\`diff
@@ -19,3 +19,4 @@
 fn finish() {
+    close();
 }
\`\`\`
<!-- /diff -->
<!-- comment: @another-reviewer 2026-11-23T18:42:00Z -->
Please close the handle.
<!-- /comment -->`

  function Harness() {
    const [body, setBody] = useState(originalBody)
    return (
      <div
        className="session-review-panel"
        data-size="desktop"
        style={{ width: '640px', height: '900px', display: 'flex' }}
      >
        <ReviewDocumentPanel
          summary={summary}
          frontmatter={{ submit: false }}
          body={body}
          onBodyChange={(nextBody) => {
            setBody(nextBody)
          }}
          onSave={() => savedBodies.push(body)}
        />
      </div>
    )
  }

  await page.viewport(640, 900)
  root = createRoot(container)
  act(() => root?.render(<Harness />))

  await act(async () => {
    await page
      .getByRole('textbox', { name: 'Your reply to src/example.rs' })
      .fill('Use a bounded retry.\n\nKeep the limit configurable.')
  })
  await act(async () => {
    await page.getByRole('checkbox', { name: 'Resolve' }).first().click()
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Save' }).click()
  })

  const expectedBody = [
    '<!-- thread: THREAD_fixture_1 path: src/example.rs:9 author: @sample-reviewer -->',
    '- [x] resolve',
    '<!-- diff -->',
    '```diff',
    '@@ -8,3 +8,4 @@',
    ' fn handle() {',
    '+    retry();',
    ' }',
    '```',
    '<!-- /diff -->',
    '<!-- comment: @sample-reviewer 2026-11-23T18:30:00Z -->',
    'Keep this change small.',
    '<!-- /comment -->',
    'Use a bounded retry.',
    '',
    'Keep the limit configurable.',
    '',
    '<!-- thread: THREAD_fixture_2 path: src/other.rs:20 author: @another-reviewer -->',
    '- [ ] resolve',
    '<!-- diff -->',
    '```diff',
    '@@ -19,3 +19,4 @@',
    ' fn finish() {',
    '+    close();',
    ' }',
    '```',
    '<!-- /diff -->',
    '<!-- comment: @another-reviewer 2026-11-23T18:42:00Z -->',
    'Please close the handle.',
    '<!-- /comment -->',
  ].join('\n')
  expect(savedBodies).toEqual([expectedBody])
})

it('shows wrapped mobile review replies without an inner textarea scroll', async () => {
  const localContainer = document.createElement('div')
  document.body.append(localContainer)
  const localRoot = createRoot(localContainer)
  const summary = {
    id: 'fixture-review-replies',
    kind: 'review_replies' as const,
    target: {
      repository: 'example/web-app',
      pullRequestNumber: 2049,
      threadCount: 1,
    },
    startedAt: Date.parse('2026-01-15T10:30:00Z'),
    canSave: true,
    canFinish: true,
  }
  const initialBody = `<!-- thread: THREAD_sample_1 path: src/preflight.ts:42 author: @sample-reviewer -->
- [ ] resolve
<!-- diff -->
\`\`\`diff
@@ -39,5 +39,7 @@
   const target = msg.target;
-  if (!target) return fail('no target');
>+ if (target == null) {
+    return fail('no target');
+  }
\`\`\`
<!-- /diff -->
<!-- comment: @sample-reviewer 2026-01-15T10:30:00Z -->
Could this accept null?
<!-- /comment -->
Initial reply.`
  const editedReply = `This reply grows after it is edited on a phone.
Every wrapped line remains visible inside the field.
The reply field grows to fit long lines at the current width.
Further viewport changes keep the complete text readable.
No later step needs to repeat this validation.
The tests cover the boundary values and expected errors.
The result stays consistent across the related handlers.
The caller can follow the same rule for each input.
This reply remains readable when its lines wrap on a phone.`

  function Harness() {
    const [body, setBody] = useState(initialBody)
    return (
      <div
        className="session-review-panel"
        data-size="phone"
        style={{ width: '390px', height: '844px', display: 'flex' }}
      >
        <ReviewDocumentPanel
          summary={summary}
          frontmatter={{ submit: false }}
          body={body}
          isMobile
          onBodyChange={setBody}
        />
      </div>
    )
  }

  try {
    act(() => {
      localRoot.render(<Harness />)
    })

    const content = localContainer.querySelector<HTMLElement>(
      '.review-document-content',
    )
    const preview = localContainer.querySelector<HTMLElement>(
      '.review-document-preview-column',
    )
    const reply = localContainer.querySelector<HTMLTextAreaElement>(
      '.review-document-thread-reply textarea',
    )
    if (content === null || preview === null || reply === null) {
      throw new Error('The mobile review reply preview was not rendered.')
    }

    await act(async () => {
      await page
        .getByRole('textbox', { name: 'Your reply to src/preflight.ts' })
        .fill(editedReply)
    })

    const snapshot = () => ({
      contentCanScroll: content.scrollHeight > content.clientHeight,
      previewOverflowY: getComputedStyle(preview).overflowY,
      replyOverflowY: getComputedStyle(reply).overflowY,
      replyTextFits: reply.scrollHeight <= reply.clientHeight,
      replyValue: reply.value,
    })
    expect(snapshot()).toEqual({
      contentCanScroll: true,
      previewOverflowY: 'visible',
      replyOverflowY: 'hidden',
      replyTextFits: true,
      replyValue: editedReply,
    })
  } finally {
    act(() => {
      localRoot.unmount()
    })
    localContainer.remove()
  }
})

it('offers Preview and Edit without framing the preview', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-issue-comment',
          kind: 'issue_comment',
          target: { repository: 'example/web-app', issueNumber: 412 },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{}}
        body="Fixture body."
      />,
    ),
  )

  const preview = container.querySelector<HTMLElement>(
    '.review-document-preview-column',
  )
  if (preview === null) {
    throw new Error('The draft preview was not rendered.')
  }
  const snapshot = () => ({
    buttons: Array.from(
      container.querySelectorAll('.review-document-body-heading button'),
      (button) => button.textContent,
    ),
    previewPadding: getComputedStyle(preview).padding,
    previewBorderWidth: getComputedStyle(preview).borderWidth,
    previewSelected: container
      .querySelector('.review-document-view-toggle button')
      ?.getAttribute('aria-pressed'),
  })
  expect(snapshot()).toEqual({
    buttons: ['Preview', 'Edit'],
    previewPadding: '0px',
    previewBorderWidth: '0px',
    previewSelected: 'true',
  })
})

it.each(['preview', 'edit'] as const)(
  'shows a PR title at the start of frontmatter in %s mode when it has no other fields',
  (view) => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentPanel
          summary={{
            id: 'fixture-pr-draft',
            kind: 'pr_draft',
            target: { repository: 'example/service', branch: 'retry-policy' },
            canSave: true,
            canFinish: true,
          }}
          frontmatter={{ title: 'Fixture title' }}
          body="Fixture body."
          view={view}
        />,
      ),
    )

    const snapshot = () => ({
      frontmatterHeading: container.querySelector(
        '.review-document-frontmatter h2',
      )?.textContent,
      title: container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value,
      titleIsInFrontmatter: (() => {
        const frontmatter = container.querySelector(
          '.review-document-frontmatter',
        )
        const title = container.querySelector(
          'textarea[aria-label="Draft title"]',
        )
        return (
          frontmatter !== null && title !== null && frontmatter.contains(title)
        )
      })(),
    })
    expect(snapshot()).toEqual({
      frontmatterHeading: 'FRONTMATTER',
      title: 'Fixture title',
      titleIsInFrontmatter: true,
    })
  },
)

it('omits frontmatter and the PR title when frontmatter is null', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-pr-draft-without-frontmatter',
          kind: 'pr_draft',
          target: { repository: 'example/service', branch: 'retry-policy' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={null}
        body="Fixture body."
      />,
    ),
  )

  const snapshot = () => ({
    frontmatter: container.querySelector('.review-document-frontmatter'),
    title: container.querySelector('textarea[aria-label="Draft title"]'),
  })
  expect(snapshot()).toEqual({ frontmatter: null, title: null })
})

it('places additional PR frontmatter fields after the title', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-pr-draft',
          kind: 'pr_draft',
          target: { repository: 'example/service', branch: 'retry-policy' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{ title: 'Fixture title', summary: 'Fixture summary' }}
        body="Fixture body."
      />,
    ),
  )

  const frontmatter = container.querySelector('.review-document-frontmatter')
  const snapshot = () => ({
    children: Array.from(frontmatter?.children ?? [], (child) => child.tagName),
    title: frontmatter?.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )?.value,
    summary: frontmatter?.querySelector<HTMLInputElement>(
      'input[aria-label="summary"]',
    )?.value,
  })
  expect(snapshot()).toEqual({
    children: ['H2', 'LABEL', 'DL'],
    title: 'Fixture title',
    summary: 'Fixture summary',
  })
})

it.each([
  { name: 'cannot be saved', canSave: false, status: 'idle' as const },
  { name: 'is being saved', canSave: true, status: 'saving' as const },
  { name: 'is being finished', canSave: true, status: 'finishing' as const },
  { name: 'is being submitted', canSave: true, status: 'submitting' as const },
])('disables a PR title while it $name', ({ canSave, status }) => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-pr-draft',
          kind: 'pr_draft',
          target: { repository: 'example/service', branch: 'retry-policy' },
          canSave: true,
          canFinish: true,
        }}
        canSave={canSave}
        status={status}
        frontmatter={{ title: 'Fixture title' }}
        body="Fixture body."
      />,
    ),
  )

  const snapshot = () => ({
    disabled: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )?.disabled,
  })
  expect(snapshot()).toEqual({ disabled: true })
})

it('starts the comparison below the draft status row without the title input', () => {
  const summary = {
    id: 'fixture-pr-draft',
    kind: 'pr_draft' as const,
    target: { repository: 'example/service', branch: 'retry-policy' },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ title: 'My draft' }}
        body="## Why\nMy reason."
        conflict="compare"
        baseDocument={{
          id: summary.id,
          revision: 'fixture-opened-revision',
          frontmatter: { title: 'My draft' },
          body: '## Why\nMy reason.',
        }}
        latestDocument={{
          id: summary.id,
          revision: 'fixture-latest-revision',
          frontmatter: { title: 'Agent draft' },
          body: '## Why\nAgent reason.',
        }}
      />,
    ),
  )

  const snapshot = () => {
    const statusRow = container.querySelector(
      '.review-document-heading-context',
    )
    const comparison = container.querySelector('.review-document-conflict')
    return {
      draftTitle: container.querySelector('textarea[aria-label="Draft title"]'),
      conflictBand: container.querySelector('.review-document-conflict-band'),
      comparisonFollowsStatusRow:
        statusRow !== null &&
        comparison !== null &&
        (statusRow.compareDocumentPosition(comparison) &
          Node.DOCUMENT_POSITION_FOLLOWING) !==
          0,
    }
  }
  expect(snapshot()).toEqual({
    draftTitle: null,
    conflictBand: null,
    comparisonFollowsStatusRow: true,
  })
})

it('marks nested conflict rows from the version Keep my version will retain', () => {
  const summary = {
    id: 'fixture-pr-draft',
    kind: 'pr_draft' as const,
    target: { repository: 'example/service', branch: 'retry-policy' },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{ x: { a: 1 } }}
        body=""
        conflict="compare"
        baseDocument={{
          id: summary.id,
          revision: 'fixture-opened-revision',
          frontmatter: {},
          body: '',
        }}
        latestDocument={{
          id: summary.id,
          revision: 'fixture-latest-revision',
          frontmatter: { x: { b: 2 } },
          body: '',
        }}
      />,
    ),
  )

  const snapshot = () =>
    Array.from(
      container.querySelectorAll('.review-document-conflict-row'),
      (row) => ({
        field: row.querySelector('header strong')?.textContent,
        actor: row.querySelector('.review-document-conflict-actor')
          ?.textContent,
        actorClass: row.querySelector('.review-document-conflict-actor')
          ?.className,
        values: Array.from(
          row.querySelectorAll('.review-document-conflict-value'),
          (value) => {
            const lines = Array.from(
              value.querySelectorAll('.review-document-conflict-line'),
              (line) => line.textContent,
            ).join('\n')
            return (
              value.querySelector('.review-document-conflict-missing')
                ?.textContent ?? lines
            )
          },
        ),
      }),
    )
  expect(snapshot()).toEqual([
    {
      field: 'x.a',
      actor: 'You changed this · Keep will use Yours',
      actorClass:
        'review-document-conflict-actor review-document-conflict-actor--yours',
      values: ['1', '(not in the latest)'],
    },
    {
      field: 'x.b',
      actor: 'The agent changed this · Keep will use Yours',
      actorClass:
        'review-document-conflict-actor review-document-conflict-actor--latest',
      values: ['(not in your version)', '2'],
    },
  ])
})

it('summarizes deleted body lines without showing the base value in comparison', () => {
  const summary = {
    id: 'fixture-pr-draft',
    kind: 'pr_draft' as const,
    target: { repository: 'example/service', branch: 'retry-policy' },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{}}
        body={'## Why\nretain'}
        conflict="compare"
        baseDocument={{
          id: summary.id,
          revision: 'fixture-opened-revision',
          frontmatter: {},
          body: '## Why\nretain\nremove',
        }}
        latestDocument={{
          id: summary.id,
          revision: 'fixture-latest-revision',
          frontmatter: {},
          body: '## Why\nretain\nagent',
        }}
      />,
    ),
  )

  const snapshot = () =>
    Array.from(
      container.querySelectorAll('.review-document-conflict-row'),
      (row) => ({
        field: row.querySelector('header strong')?.textContent,
        actor: row.querySelector('.review-document-conflict-actor')
          ?.textContent,
        values: Array.from(
          row.querySelectorAll('.review-document-conflict-value'),
          (value) => {
            const lines = Array.from(
              value.querySelectorAll('.review-document-conflict-line'),
              (line) => line.textContent,
            ).join('\n')
            return (
              value.querySelector('.review-document-conflict-missing')
                ?.textContent ?? lines
            )
          },
        ),
      }),
    )
  expect(snapshot()).toEqual([
    {
      field: '## Why',
      actor: 'You changed this · Keep will use Yours',
      values: ['(not in your version)', 'agent'],
    },
  ])
})

it('does not offer Copy for a deleted-only previous body edit', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-draft',
          kind: 'draft',
          target: { path: 'docs/retry-plan.md' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{}}
        body="retain"
        conflict="reedit"
        previousEdits={[
          {
            field: '## Why',
            before: 'retain\nremove',
            value: 'retain',
            isBodySection: true,
          },
        ]}
      />,
    ),
  )

  const snapshot = () => ({
    heading: container.querySelector('.review-document-reedit-heading span')
      ?.textContent,
    edits: Array.from(
      container.querySelectorAll('.review-document-previous-edits li'),
      (edit) => ({
        field: edit.querySelector('strong')?.textContent,
        value: edit.querySelector('pre')?.textContent,
        removedLines: Array.from(
          edit.querySelectorAll('.review-document-previous-edit-line--removed'),
          (line) => line.textContent,
        ),
        copy: edit.querySelector('button')?.textContent ?? null,
      }),
    ),
  })
  expect(snapshot()).toEqual({
    heading: 'Loaded the latest. Your edits from before:',
    edits: [
      {
        field: '## Why',
        value: 'remove',
        removedLines: ['remove'],
        copy: null,
      },
    ],
  })
})

it('offers Copy for an added blank body line', async () => {
  const writeText = vi.fn<(text: string) => Promise<void>>(() =>
    Promise.resolve(),
  )
  const originalClipboard = Object.getOwnPropertyDescriptor(
    navigator,
    'clipboard',
  )
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  restoreClipboard = () => {
    if (originalClipboard === undefined) {
      Reflect.deleteProperty(navigator, 'clipboard')
    } else {
      Object.defineProperty(navigator, 'clipboard', originalClipboard)
    }
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-draft',
          kind: 'draft',
          target: { path: 'docs/retry-plan.md' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{}}
        body="Paragraph one.\nParagraph two."
        conflict="reedit"
        previousEdits={[
          {
            field: '## Why',
            before: 'Paragraph one.\nParagraph two.',
            value: 'Paragraph one.\n\nParagraph two.',
            isBodySection: true,
          },
        ]}
      />,
    ),
  )

  await page.getByRole('button', { name: 'Copy ## Why edit 1' }).click()
  await vi.waitFor(() => {
    if (
      container.querySelector('.sr-only[role="status"]')?.textContent !==
      '## Why copied'
    ) {
      throw new Error('The blank body line was not announced as copied')
    }
  })

  const snapshot = () => ({
    copy: container.querySelector('.review-document-previous-edit-copy')
      ?.textContent,
    lines: Array.from(
      container.querySelectorAll('.review-document-previous-edits pre > *'),
      (line) => ({ text: line.textContent, className: line.className }),
    ),
    status: container.querySelector('.sr-only[role="status"]')?.textContent,
    clipboardCalls: writeText.mock.calls,
  })
  expect(snapshot()).toEqual({
    copy: 'Copy',
    lines: [
      {
        text: '\u00a0',
        className: 'review-document-previous-edit-line',
      },
    ],
    status: '## Why copied',
    clipboardCalls: [['\n']],
  })
})

it('aligns section value lines beside their labels', () => {
  const summary = {
    id: 'fixture-pr-draft',
    kind: 'pr_draft' as const,
    target: { repository: 'example/service', branch: 'retry-policy' },
    canSave: true,
    canFinish: true,
  }
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={summary}
        frontmatter={{}}
        body={'## Why\nkeep\nmy first line\nmy second line'}
        conflict="compare"
        baseDocument={{
          id: summary.id,
          revision: 'fixture-opened-revision',
          frontmatter: {},
          body: '## Why\nkeep\nold first line\nold second line',
        }}
        latestDocument={{
          id: summary.id,
          revision: 'fixture-latest-revision',
          frontmatter: {},
          body: '## Why\nkeep\nagent first line\nagent second line',
        }}
      />,
    ),
  )

  const snapshot = () =>
    Array.from(
      container.querySelectorAll('.review-document-conflict-value'),
      (value) => {
        const label = value.querySelector('strong')
        const lines = Array.from(
          value.querySelectorAll('.review-document-conflict-line'),
        )
        return {
          labelAndFirstLineShareRow:
            label !== null &&
            lines[0] !== undefined &&
            label.getBoundingClientRect().top ===
              lines[0].getBoundingClientRect().top,
          subsequentLinesAlign:
            lines.length > 1 &&
            lines.every(
              (line) =>
                line.getBoundingClientRect().left ===
                lines[0]?.getBoundingClientRect().left,
            ),
        }
      },
    )
  expect(snapshot()).toEqual([
    {
      labelAndFirstLineShareRow: true,
      subsequentLinesAlign: true,
    },
    {
      labelAndFirstLineShareRow: true,
      subsequentLinesAlign: true,
    },
  ])
})

it('keeps a draft that cannot be saved readable while disabling its actions', async () => {
  await page.viewport(390, 844)
  const summary = {
    id: 'fixture-unsavable-draft',
    kind: 'draft' as const,
    target: { path: 'docs/retry-plan.md' },
    canSave: false,
    canFinish: false,
  }
  const onSave = vi.fn()
  const onFinish = vi.fn()
  function UnsavableDraftHarness() {
    const [view, setView] = useState<'edit' | 'preview'>('preview')
    return (
      <ReviewDocumentPanel
        summary={summary}
        canSave={false}
        canFinish={false}
        frontmatter={{ title: 'Unsavable title', enabled: true }}
        body="Unsavable draft body."
        view={view}
        onViewChange={setView}
        onSave={onSave}
        onFinish={onFinish}
      />
    )
  }

  root = createRoot(container)
  act(() => root?.render(<UnsavableDraftHarness />))
  const preview = {
    metadataInputsDisabled: Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.review-document-frontmatter input',
      ),
      (input) => input.disabled,
    ),
    saveDisabled: container.querySelector<HTMLButtonElement>(
      '.review-document-actions button:not(.review-document-finish)',
    )?.disabled,
    finishDisabled: container.querySelector<HTMLButtonElement>(
      '.review-document-finish',
    )?.disabled,
    body: container.querySelector('.review-document-body')?.textContent,
  }

  await act(async () => {
    await page.getByRole('button', { name: 'Edit' }).click()
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '.review-document-actions button:not(.review-document-finish)',
      )
      ?.click()
    container
      .querySelector<HTMLButtonElement>('.review-document-finish')
      ?.click()
  })

  const frontmatter = container.querySelector<HTMLElement>(
    '.review-document-frontmatter',
  )
  const snapshot = () => ({
    preview,
    edit: {
      view: container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-view'),
      frontmatterDisplay:
        frontmatter === null ? null : getComputedStyle(frontmatter).display,
      metadataInputsDisabled: Array.from(
        container.querySelectorAll<HTMLInputElement>(
          '.review-document-frontmatter input',
        ),
        (input) => input.disabled,
      ),
      bodyEditorDisabled:
        container
          .querySelector('.review-document-editor .cm-content')
          ?.getAttribute('contenteditable') === 'false',
      saveDisabled: container.querySelector<HTMLButtonElement>(
        '.review-document-actions button:not(.review-document-finish)',
      )?.disabled,
      finishDisabled: container.querySelector<HTMLButtonElement>(
        '.review-document-finish',
      )?.disabled,
    },
    callbacks: {
      save: onSave.mock.calls.length,
      finish: onFinish.mock.calls.length,
    },
  })
  expect(snapshot()).toEqual({
    preview: {
      metadataInputsDisabled: [true, true],
      saveDisabled: true,
      finishDisabled: true,
      body: 'Unsavable draft body.',
    },
    edit: {
      view: 'edit',
      frontmatterDisplay: 'flex',
      metadataInputsDisabled: [true, true],
      bodyEditorDisabled: true,
      saveDisabled: true,
      finishDisabled: true,
    },
    callbacks: { save: 0, finish: 0 },
  })
})

it('keeps the mobile preview usable when metadata fills the viewport', async () => {
  await page.viewport(390, 844)
  container.style.width = '390px'
  container.style.height = '844px'
  container.style.display = 'flex'
  root = createRoot(container)
  act(() =>
    root?.render(
      <div
        style={{
          width: '390px',
          height: '844px',
          display: 'flex',
          flexDirection: 'column',
        }}
      >
        <ReviewDocumentPanel
          frontmatter={Object.fromEntries(
            Array.from({ length: 20 }, (_, index) => [
              `field-${String(index + 1)}`,
              `value-${String(index + 1)}`,
            ]),
          )}
          body="A review document with a long body."
        />
      </div>,
    ),
  )

  const bodyEditor = container.querySelector<HTMLElement>(
    '.review-document-body-editor',
  )
  const content = container.querySelector<HTMLElement>(
    '.review-document-content',
  )
  const metadata = container.querySelector<HTMLElement>(
    '.review-document-frontmatter',
  )
  const previewColumn = container.querySelector<HTMLElement>(
    '.review-document-preview-column',
  )
  if (
    bodyEditor === null ||
    content === null ||
    metadata === null ||
    previewColumn === null
  ) {
    throw new Error('The mobile review editor layout was not rendered.')
  }

  const snapshot = () => ({
    contentOverflowY: getComputedStyle(content).overflowY,
    contentCanScroll: content.scrollHeight > content.clientHeight,
    metadataOverflowY: getComputedStyle(metadata).overflowY,
    previewOverflowY: getComputedStyle(previewColumn).overflowY,
    bodyEditorCanGrow: bodyEditor.scrollHeight <= content.scrollHeight,
  })
  expect(snapshot()).toEqual({
    contentOverflowY: 'auto',
    contentCanScroll: true,
    metadataOverflowY: 'visible',
    previewOverflowY: 'visible',
    bodyEditorCanGrow: true,
  })
})

it.each([
  {
    view: 'preview' as const,
    contentOverflowY: 'auto',
    contentCanScroll: true,
    metadataOverflowY: 'visible',
    metadataCanScroll: false,
  },
  {
    view: 'edit' as const,
    contentOverflowY: 'hidden',
    contentCanScroll: false,
    metadataOverflowY: 'auto',
    metadataCanScroll: true,
  },
])(
  'keeps long issue metadata reachable in mobile $view mode',
  async ({
    view,
    contentOverflowY,
    contentCanScroll,
    metadataOverflowY,
    metadataCanScroll,
  }) => {
    await page.viewport(390, 844)
    container.style.width = '390px'
    container.style.height = '844px'
    container.style.display = 'flex'
    root = createRoot(container)
    act(() =>
      root?.render(
        <div
          className="session-review-panel"
          data-size="phone"
          style={{ width: '390px', height: '844px', display: 'flex' }}
        >
          <ReviewDocumentPanel
            summary={{
              id: 'fixture-issue-body',
              kind: 'issue_body',
              target: {
                repository: 'example/web-app',
                issueNumber: 418,
                title: 'Configure retry limits',
              },
              startedAt: Date.now(),
              canSave: true,
              canFinish: true,
            }}
            frontmatter={{
              title: 'Configure retry limits',
              labels: Array.from(
                { length: 40 },
                (_, index) => `sample-label-${String(index + 1)}`,
              ),
              submit: false,
            }}
            body="## Summary\n\nThe retry limit can be configured."
            isMobile
            view={view}
          />
        </div>,
      ),
    )

    const content = container.querySelector<HTMLElement>(
      '.review-document-content',
    )
    const metadata = container.querySelector<HTMLElement>(
      '.review-document-issue-frontmatter',
    )
    if (content === null || metadata === null) {
      throw new Error('The mobile issue metadata layout was not rendered.')
    }

    const snapshot = () => ({
      contentOverflowY: getComputedStyle(content).overflowY,
      contentCanScroll: content.scrollHeight > content.clientHeight,
      metadataOverflowY: getComputedStyle(metadata).overflowY,
      metadataCanScroll: metadata.scrollHeight > metadata.clientHeight,
    })
    expect(snapshot()).toEqual({
      contentOverflowY,
      contentCanScroll,
      metadataOverflowY,
      metadataCanScroll,
    })
  },
)

it('keeps overflowing issue preview content horizontally reachable on mobile', () => {
  const localContainer = document.createElement('div')
  document.body.append(localContainer)
  const localRoot = createRoot(localContainer)
  const overflowingLabel = 'samplelabel'.repeat(24)

  try {
    act(() => {
      localRoot.render(
        <div
          className="session-review-panel"
          data-size="phone"
          style={{ width: '390px', height: '844px', display: 'flex' }}
        >
          <ReviewDocumentPanel
            summary={{
              id: 'fixture-issue-body',
              kind: 'issue_body',
              target: {
                repository: 'example/web-app',
                issueNumber: 418,
                title: 'Configure retry limits',
              },
              startedAt: Date.parse('2026-01-15T10:30:00Z'),
              canSave: true,
              canFinish: true,
            }}
            frontmatter={{
              title: 'Configure retry limits',
              labels: [overflowingLabel],
              submit: false,
            }}
            body="## Summary\n\nDetails."
            isMobile
            view="preview"
          />
        </div>,
      )
    })

    const content = localContainer.querySelector<HTMLElement>(
      '.review-document-content',
    )
    if (content === null) {
      throw new Error('The mobile issue preview was not rendered.')
    }

    content.scrollLeft = content.scrollWidth
    const snapshot = () => ({
      contentHasOverflowX: content.scrollWidth > content.clientWidth,
      contentOverflowX: getComputedStyle(content).overflowX,
      canReachRightEdge:
        content.scrollLeft === content.scrollWidth - content.clientWidth,
    })
    expect(snapshot()).toEqual({
      contentHasOverflowX: true,
      contentOverflowX: 'auto',
      canReachRightEdge: true,
    })
  } finally {
    act(() => {
      localRoot.unmount()
    })
    localContainer.remove()
  }
})

it('keeps new issue draft controls reachable in a short desktop panel', async () => {
  await page.viewport(640, 360)
  container.style.width = '640px'
  container.style.height = '360px'
  container.style.display = 'flex'
  root = createRoot(container)
  act(() =>
    root?.render(
      <div
        className="session-review-panel"
        data-size="desktop"
        style={{ width: '100%', height: '100%', display: 'flex' }}
      >
        <ReviewDocumentPanel
          summary={{
            id: 'fixture-short-issue-draft',
            kind: 'draft',
            target: { repository: 'sample-owner/sample-repository' },
            canSave: true,
            canFinish: true,
          }}
          frontmatter={{
            title: 'Fixture issue title',
            labels: ['sample-label'],
            assignees: ['sample-maintainer'],
            parentIssue: 'sample-owner/sample-repository#40',
            subIssues: ['sample-owner/sample-repository#41'],
            submit: false,
          }}
          body="Fixture issue body."
          view="edit"
        />
      </div>,
    ),
  )

  const content = container.querySelector<HTMLElement>(
    '.review-document-content',
  )
  const lastField = container.querySelector<HTMLButtonElement>(
    '.review-document-issue-sub-items > button',
  )
  const bodyToolbar = container.querySelector<HTMLElement>(
    '.review-document-view-toggle',
  )
  if (content === null || lastField === null || bodyToolbar === null) {
    throw new Error('The short desktop issue draft layout was not rendered.')
  }

  content.scrollTop = content.scrollHeight
  const contentRect = content.getBoundingClientRect()
  const lastFieldRect = lastField.getBoundingClientRect()
  const bodyToolbarRect = bodyToolbar.getBoundingClientRect()
  const snapshot = () => ({
    overflowY: getComputedStyle(content).overflowY,
    canScroll: content.scrollHeight > content.clientHeight,
    lastFieldReachable:
      lastFieldRect.top >= contentRect.top &&
      lastFieldRect.bottom <= contentRect.bottom,
    bodyToolbarReachable:
      bodyToolbarRect.top >= contentRect.top &&
      bodyToolbarRect.bottom <= contentRect.bottom,
  })
  expect(snapshot()).toEqual({
    overflowY: 'auto',
    canScroll: true,
    lastFieldReachable: true,
    bodyToolbarReachable: true,
  })
})

it('creates a new issue draft or sends it back through its action buttons', async () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-new-issue',
          kind: 'draft',
          target: { repository: 'sample-owner/sample-repository' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{ title: 'Fixture issue title', submit: false }}
        body="Fixture issue body"
        isMobile
        onSubmit={(action) => directActions.push(action)}
        onFinish={() => directActions.push('send_back')}
      />,
    ),
  )

  await act(async () => {
    await page.getByRole('button', { name: 'Create issue' }).click()
    await page.getByRole('button', { name: 'Send back' }).click()
  })
  const snapshot = () => ({
    buttons: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.review-document-direct-button-row button',
      ),
      (button) => ({
        label: button.textContent,
        primary: button.classList.contains('review-document-finish'),
      }),
    ),
    help: container.querySelector('.review-document-direct-help')?.textContent,
    actions: directActions,
  })
  expect(snapshot()).toEqual({
    buttons: [
      { label: 'Save', primary: false },
      { label: 'Send back', primary: false },
      { label: 'Create issue', primary: true },
    ],
    help: 'Create issue creates it on sample-owner/sample-repository right away. Send back returns your edits to the session.',
    actions: ['create_issue', 'send_back'],
  })
})

it('dims the buttons and says it is creating while the issue is created', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-new-issue',
          kind: 'draft',
          target: { repository: 'sample-owner/sample-repository' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{ title: 'Fixture issue title', submit: false }}
        body="Fixture issue body"
        isMobile
        status="submitting"
        pendingAction="create_issue"
      />,
    ),
  )

  const row = container.querySelector<HTMLElement>(
    '.review-document-direct-button-row',
  )
  const snapshot = () => ({
    opacity: row === null ? null : getComputedStyle(row).opacity,
    buttons: Array.from(row?.querySelectorAll('button') ?? [], (button) => ({
      label: button.textContent,
      disabled: button.disabled,
      opacity: getComputedStyle(button).opacity,
    })),
  })
  expect(snapshot()).toEqual({
    opacity: '0.5',
    buttons: [
      { label: 'Save', disabled: true, opacity: '1' },
      { label: 'Send back', disabled: true, opacity: '1' },
      { label: 'Creating issue…', disabled: true, opacity: '1' },
    ],
  })
})

it.each([
  { device: 'mobile', width: 390 },
  { device: 'desktop', width: 1280 },
])(
  'keeps the review actions visible while document content scrolls at $device width',
  async ({ width }) => {
    await page.viewport(width, 844)
    container.style.width = `${String(width)}px`
    container.style.height = '360px'
    container.style.display = 'flex'
    root = createRoot(container)
    act(() =>
      root?.render(
        <div
          className="session-review-panel"
          data-size={width === 390 ? 'phone' : 'desktop'}
          style={{ width: '100%', height: '100%', display: 'flex' }}
        >
          <ReviewDocumentPanel
            frontmatter={Object.fromEntries(
              Array.from({ length: 20 }, (_, index) => [
                `field-${String(index + 1)}`,
                `value-${String(index + 1)}`,
              ]),
            )}
            body={Array.from(
              { length: 80 },
              (_, index) => `Document line ${String(index + 1)}`,
            ).join('\n')}
            view="edit"
          />
        </div>,
      ),
    )

    const panel = container.querySelector<HTMLElement>('.review-document-panel')
    const scroller = container.querySelector<HTMLElement>('.cm-scroller')
    const footer = container.querySelector<HTMLElement>(
      '.review-document-actions',
    )
    if (panel === null || scroller === null || footer === null) {
      throw new Error('Review document layout elements were not rendered.')
    }

    const readActionBounds = () => {
      const panelRect = panel.getBoundingClientRect()
      const footerRect = footer.getBoundingClientRect()
      const actionButtonRects = Array.from(
        footer.querySelectorAll<HTMLButtonElement>('button'),
        (button) => button.getBoundingClientRect(),
      )

      return {
        footer: { top: footerRect.top, bottom: footerRect.bottom },
        footerWithinPanel:
          footerRect.top >= panelRect.top &&
          footerRect.bottom <= panelRect.bottom,
        buttons: actionButtonRects.map((rect) => ({
          top: rect.top,
          bottom: rect.bottom,
          withinPanel:
            rect.top >= panelRect.top && rect.bottom <= panelRect.bottom,
        })),
      }
    }

    const boundsAtStart = readActionBounds()
    act(() => {
      scroller.scrollTop = scroller.scrollHeight
    })
    const boundsAtEnd = readActionBounds()
    const maxScrollTop = scroller.scrollHeight - scroller.clientHeight

    const snapshot = () => ({
      editorOverflowY: getComputedStyle(scroller).overflowY,
      contentCanScroll: maxScrollTop > 0,
      contentReachedEnd: scroller.scrollTop >= maxScrollTop,
      footerWithinPanelAtStart: boundsAtStart.footerWithinPanel,
      footerWithinPanelAtEnd: boundsAtEnd.footerWithinPanel,
      actionButtonsWithinPanelAtStart: boundsAtStart.buttons.map(
        (button) => button.withinPanel,
      ),
      actionButtonsWithinPanelAtEnd: boundsAtEnd.buttons.map(
        (button) => button.withinPanel,
      ),
      footerStayedInPlace:
        boundsAtStart.footer.top === boundsAtEnd.footer.top &&
        boundsAtStart.footer.bottom === boundsAtEnd.footer.bottom,
      actionButtonsStayedInPlace:
        boundsAtStart.buttons.length === boundsAtEnd.buttons.length &&
        boundsAtStart.buttons.every((button, index) => {
          const endButton = boundsAtEnd.buttons[index]
          return (
            endButton !== undefined &&
            button.top === endButton.top &&
            button.bottom === endButton.bottom
          )
        }),
    })

    expect(snapshot()).toEqual({
      editorOverflowY: 'auto',
      contentCanScroll: true,
      contentReachedEnd: true,
      footerWithinPanelAtStart: true,
      footerWithinPanelAtEnd: true,
      actionButtonsWithinPanelAtStart: [true, true],
      actionButtonsWithinPanelAtEnd: [true, true],
      footerStayedInPlace: true,
      actionButtonsStayedInPlace: true,
    })
  },
)

it('disables frontmatter and Markdown editing while a request is in progress', async () => {
  root = createRoot(container)
  act(() => root?.render(<ReviewDocumentHarness status="saving" />))
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const stateSnapshot = () => ({
    frontmatterInputs: Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.review-document-frontmatter input',
      ),
      (input) => input.disabled,
    ),
    markdownEditable: container
      .querySelector('.review-document-editor .cm-content')
      ?.getAttribute('contenteditable'),
    saveDisabled: container.querySelector<HTMLButtonElement>(
      '.review-document-actions button',
    )?.disabled,
    finishDisabled: container.querySelector<HTMLButtonElement>(
      '.review-document-finish',
    )?.disabled,
  })

  expect(stateSnapshot()).toEqual({
    frontmatterInputs: [true, true, true, true, true, true, true],
    markdownEditable: 'false',
    saveDisabled: true,
    finishDisabled: true,
  })
})

it('shows a new rewrite band while keeping previous edits in re-edit mode', () => {
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        summary={{
          id: 'fixture-pr-draft',
          kind: 'pr_draft',
          target: { repository: 'sample-owner/sample-repository' },
          canSave: true,
          canFinish: true,
        }}
        frontmatter={{ title: 'My updated draft' }}
        body="My updated body"
        conflict="reedit"
        newerVersionAvailable
        previousEdits={[{ field: 'PR title', value: 'My first edit' }]}
      />,
    ),
  )

  const snapshot = () => ({
    band: container.querySelector('.review-document-conflict-band')
      ?.textContent,
    noticesCount: container.querySelectorAll(
      '.review-document-navigation-notices',
    ).length,
    noticesOutsideHeader:
      container.querySelector('.review-document-navigation-notices')
        ?.parentElement === container.querySelector('.review-document-panel'),
    noticesImmediatelyAfterHeader: (() => {
      const header = container.querySelector('.review-document-header')
      const notices = container.querySelector(
        '.review-document-navigation-notices',
      )
      return (
        header !== null &&
        notices !== null &&
        header.getBoundingClientRect().bottom ===
          notices.getBoundingClientRect().top
      )
    })(),
    noticesBeforeTitle: (() => {
      const notices = container.querySelector(
        '.review-document-navigation-notices',
      )
      const title = container.querySelector('.review-document-title-field')
      return (
        notices !== null &&
        title !== null &&
        (notices.compareDocumentPosition(title) &
          Node.DOCUMENT_POSITION_FOLLOWING) !==
          0
      )
    })(),
    previousEdits: Array.from(
      container.querySelectorAll('.review-document-previous-edits li'),
      (edit) => edit.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    band: 'Updated by the agent · your edits are keptCompare',
    noticesCount: 1,
    noticesOutsideHeader: true,
    noticesImmediatelyAfterHeader: true,
    noticesBeforeTitle: true,
    previousEdits: ['PR titleMy first editCopy'],
  })
})

it('dismisses the loaded latest notice and keeps the previous edits', async () => {
  let dismissCount = 0
  root = createRoot(container)
  act(() =>
    root?.render(
      <DismissibleReeditPanel
        onDismiss={() => {
          dismissCount += 1
        }}
      />,
    ),
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Dismiss' }).click()
  })

  const snapshot = () => ({
    band: container.querySelector('.review-document-reedit-heading') !== null,
    sectionOrder:
      container.querySelector('.review-document-previous-edit-order')
        ?.textContent ?? null,
    previousEdits: Array.from(
      container.querySelectorAll('.review-document-previous-edits li'),
      (edit) => edit.textContent,
    ),
    dismissCount,
  })
  expect(snapshot()).toEqual({
    band: false,
    sectionOrder: 'Your section order: ## What → ## Why → ## New',
    previousEdits: [
      'PR titleMy titleCopy',
      '## NewYour section order: ## What → ## Why → ## NewNovel.Copy',
    ],
    dismissCount: 1,
  })
})

it('offers a retry when the latest draft cannot be loaded for comparison', async () => {
  let retryCount = 0
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentPanel
        frontmatter={{ title: 'My draft' }}
        body="My body"
        conflict="compare"
        refreshError="The server could not be reached."
        onRetryLatest={() => {
          retryCount += 1
        }}
      />,
    ),
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Retry latest draft' }).click()
  })

  const snapshot = () => ({
    status: container.querySelector('.review-document-conflict [role="status"]')
      ?.textContent,
    retryCount,
    backButton: container.querySelector(
      '.review-document-conflict button:last-child',
    )?.textContent,
  })
  expect(snapshot()).toEqual({
    status:
      "Could not load the agent's latest draft: The server could not be reached.",
    retryCount: 1,
    backButton: 'Back to editing',
  })
})

it.each([
  {
    button: 'Send back',
    summary: {
      id: 'fixture-pr-draft',
      kind: 'pr_draft' as const,
      target: { branch: 'feature/example' },
      canSave: true,
      canFinish: true,
    },
    title: 'Did not send back · the editor in tmux has unsaved input',
    next: 'Save or discard it in tmux, then press Send back again. Your edits here are kept.',
  },
  {
    button: 'Finish',
    summary: {
      id: 'fixture-plain-draft',
      kind: 'draft' as const,
      target: { path: 'docs/example.md' },
      canSave: true,
      canFinish: true,
    },
    title: 'Did not finish · the editor in tmux has unsaved input',
    next: 'Save or discard it in tmux, then press Finish again. Your edits here are kept.',
  },
])(
  'alerts that $button was refused for unsaved input in tmux',
  async ({ button, summary, title, next }) => {
    const finishedWith: string[] = []
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentPanel
          summary={summary}
          frontmatter={{ title: 'Fixture title' }}
          body="Fixture body"
          refusedButtonLabel={button}
          onFinish={(label) => {
            finishedWith.push(label)
          }}
        />,
      ),
    )

    await act(async () => {
      await page.getByRole('button', { name: button, exact: true }).click()
    })

    const snapshot = () => ({
      alerts: Array.from(
        container.querySelectorAll('[role="alert"]'),
        (alert) => ({
          title: alert.querySelector('strong')?.textContent,
          next: alert.querySelector(':scope > div > span')?.textContent,
        }),
      ),
      finishedWith,
    })
    expect(snapshot()).toEqual({
      alerts: [{ title, next }],
      finishedWith: [button],
    })
  },
)

function refusalSummary(
  kind: ReviewDocumentSummary['kind'],
  target: ReviewDocumentSummary['target'] = {},
): ReviewDocumentSummary {
  return {
    id: 'fixture-refused',
    kind,
    target,
    canSave: true,
    canFinish: true,
  }
}

it.each([
  {
    button: 'Create PR',
    did: 'create PR',
    act: 'create the PR',
    summary: refusalSummary('pr_draft'),
  },
  {
    button: 'Submit PR',
    did: 'submit PR',
    act: 'submit the PR',
    summary: refusalSummary('pr_draft', { pullRequestLookupUnavailable: true }),
  },
  {
    button: 'Update PR #42',
    did: 'update PR #42',
    act: 'update PR #42',
    summary: refusalSummary('pr_draft', { pullRequestNumber: 42 }),
  },
  {
    button: 'Create issue',
    did: 'create issue',
    act: 'create the issue',
    summary: refusalSummary('draft', { repository: 'example/service' }),
  },
  {
    button: 'Update issue',
    did: 'update issue',
    act: 'update the issue',
    summary: refusalSummary('issue_body'),
  },
  {
    button: 'Post comment',
    did: 'post comment',
    act: 'post the comment',
    summary: refusalSummary('issue_comment'),
  },
  {
    button: 'Post replies',
    did: 'post replies',
    act: 'post the replies',
    summary: refusalSummary('review_replies'),
  },
  {
    button: 'Approve for translation',
    did: 'approve for translation',
    act: 'approve for translation',
    summary: refusalSummary('pr_draft'),
    frontmatter: { steps: { 'ready-for-translation': false } },
    body: '日本語の本文',
  },
  {
    button: 'Finish',
    did: 'finish',
    act: 'finish',
    summary: refusalSummary('draft'),
  },
  {
    button: 'Send back',
    did: 'send back',
    act: 'send back',
    summary: refusalSummary('pr_draft'),
  },
])(
  'offers to discard the input of an unresponsive editor after $button',
  async ({
    button,
    did,
    act: phrase,
    summary,
    frontmatter = { title: 'Fixture title' },
    body = 'Fixture body',
  }) => {
    let discarded = 0
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentPanel
          summary={summary}
          frontmatter={frontmatter}
          body={body}
          refusedButtonLabel={button}
          editorUnresponsive
          onDiscardEditorInput={() => {
            discarded += 1
          }}
        />,
      ),
    )

    await act(async () => {
      await page
        .getByRole('button', { name: `Discard tmux input and ${phrase}` })
        .click()
    })

    const snapshot = () => ({
      alerts: Array.from(
        container.querySelectorAll('[role="alert"]'),
        (alert) => ({
          title: alert.querySelector('strong')?.textContent,
          next: alert.querySelector(':scope > div > span')?.textContent,
        }),
      ),
      discarded,
    })
    expect(snapshot()).toEqual({
      alerts: [
        {
          title: `Did not ${did} · the editor in tmux is not responding`,
          next: `It may have unsaved input. Press ${button} to try again, or discard that input and ${phrase} now. Your edits here are kept.`,
        },
      ],
      discarded: 1,
    })
  },
)

it.each([
  {
    name: 'the review cannot be finished',
    canFinish: false,
    summary: refusalSummary('draft'),
    frontmatter: {},
    body: 'Fixture body',
    button: 'Finish',
  },
  {
    name: 'Japanese text has replaced Create PR',
    canFinish: true,
    summary: refusalSummary('pr_draft'),
    frontmatter: { steps: { 'ready-for-translation': false } },
    body: '日本語の本文',
    button: 'Create PR',
  },
])(
  'cannot discard the tmux input once $name',
  ({ canFinish, summary, frontmatter, body, button }) => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentPanel
          summary={summary}
          frontmatter={frontmatter}
          body={body}
          canFinish={canFinish}
          refusedButtonLabel={button}
          editorUnresponsive
        />,
      ),
    )

    expect(
      container.querySelector<HTMLButtonElement>('[role="alert"] button')
        ?.disabled,
    ).toBe(true)
  },
)
