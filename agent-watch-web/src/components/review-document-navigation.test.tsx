import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it } from 'vitest'

import { ReviewDocumentNavigation } from '#components/review-document-navigation'
import type { ReviewDocumentSummary } from '#components/review-document-summary'

let container: HTMLDivElement
let root: Root

beforeEach(() => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
})

function renderTarget(
  kind: ReviewDocumentSummary['kind'],
  target: ReviewDocumentSummary['target'],
) {
  act(() => {
    root.render(
      <ReviewDocumentNavigation
        summary={{
          id: 'fixture-review-document',
          kind,
          target,
          canSave: true,
          canFinish: true,
        }}
      />,
    )
  })
  const element = container.querySelector('.review-document-target')
  return {
    text: element?.textContent,
    links: Array.from(element?.querySelectorAll('a') ?? [], (link) => ({
      text: link.textContent,
      href: link.getAttribute('href'),
      target: link.getAttribute('target'),
      rel: link.getAttribute('rel'),
      label: link.getAttribute('aria-label'),
    })),
  }
}

const issueLink = {
  text: '#412',
  href: 'https://github.com/example/web-app/issues/412',
  target: '_blank',
  rel: 'noopener noreferrer',
  label: 'Open issue on GitHub',
}

const pullRequestLink = {
  text: 'PR #2049',
  href: 'https://github.com/example/web-app/pull/2049',
  target: '_blank',
  rel: 'noopener noreferrer',
  label: 'Open PR on GitHub',
}

it.each([
  {
    name: 'an issue comment',
    kind: 'issue_comment' as const,
    target: { repository: 'example/web-app', issueNumber: 412 },
    expected: { text: 'example/web-app #412', links: [issueLink] },
  },
  {
    name: 'an issue body',
    kind: 'issue_body' as const,
    target: { repository: 'example/web-app', issueNumber: 412 },
    expected: { text: 'example/web-app #412', links: [issueLink] },
  },
  {
    name: 'review replies',
    kind: 'review_replies' as const,
    target: { repository: 'example/web-app', pullRequestNumber: 2049 },
    expected: { text: 'example/web-app PR #2049', links: [pullRequestLink] },
  },
  {
    name: 'a draft of an existing PR',
    kind: 'pr_draft' as const,
    target: {
      repository: 'example/web-app',
      branch: 'feature/retry-limit',
      pullRequestNumber: 2049,
    },
    expected: {
      text: 'example/web-app PR #2049 · feature/retry-limit',
      links: [pullRequestLink],
    },
  },
  {
    name: 'a draft of a new PR',
    kind: 'pr_draft' as const,
    target: { repository: 'example/web-app', branch: 'feature/retry-limit' },
    expected: { text: 'example/web-app · feature/retry-limit', links: [] },
  },
  {
    name: 'a new issue',
    kind: 'draft' as const,
    target: { repository: 'example/web-app' },
    expected: { text: 'example/web-app', links: [] },
  },
  {
    name: 'a target without a repository',
    kind: 'review_replies' as const,
    target: { pullRequestNumber: 2049 },
    expected: { text: 'PR #2049', links: [] },
  },
  {
    name: 'a target without a number',
    kind: 'issue_body' as const,
    target: { repository: 'example/web-app' },
    expected: { text: 'example/web-app', links: [] },
  },
])('shows the target of $name', ({ kind, target, expected }) => {
  expect(renderTarget(kind, target)).toEqual(expected)
})
