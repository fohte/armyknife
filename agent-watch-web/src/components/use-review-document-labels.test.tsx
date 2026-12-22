import '#index.css'

import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ReviewDocumentLabels } from '#components/review-document-labels'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { useReviewDocumentLabels } from '#components/use-review-document-labels'

let container: HTMLDivElement
let root: Root | null = null
const changes: string[][] = []

function LabelsHarness({
  summary,
}: {
  summary: ReviewDocumentSummary | undefined
}) {
  const suggestions = useReviewDocumentLabels(summary)
  const [labels, setLabels] = useState<string[]>([])
  return (
    <ReviewDocumentLabels
      disabled={false}
      labels={labels}
      suggestions={suggestions}
      onChange={(nextLabels) => {
        changes.push(nextLabels)
        setLabels(nextLabels)
      }}
    />
  )
}

function render(summary: ReviewDocumentSummary | undefined) {
  root = createRoot(container)
  act(() => root?.render(<LabelsHarness summary={summary} />))
}

function flushFetch() {
  return act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0))
  })
}

function requestUrl(input: RequestInfo | URL) {
  if (typeof input === 'string') return input
  if (input instanceof URL) return input.href
  return input.url
}

function loadedLabelsState(requests: string[]) {
  return {
    options: Array.from(container.querySelectorAll('[role="option"]')).map(
      (option) => option.textContent,
    ),
    requests,
  }
}

function failedLoadState(requests: string[]) {
  return {
    requests,
    changes,
    listIsOpen: container.querySelector('[role="listbox"]') !== null,
  }
}

beforeEach(() => {
  changes.length = 0
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('loads labels for issue documents once per repository across document reloads', async () => {
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(Response.json(['security', 'server'])),
  )
  vi.stubGlobal('fetch', fetcher)
  const issue: ReviewDocumentSummary = {
    id: 'fixture-issue-body',
    kind: 'issue_body',
    target: { repository: 'sample-owner/sample-repository', issueNumber: 42 },
    canSave: true,
    canFinish: true,
  }
  render(issue)
  await flushFetch()

  await act(async () => {
    await page.getByRole('combobox', { name: 'Add label' }).fill('se')
  })
  act(() => {
    root?.render(
      <LabelsHarness
        summary={{
          ...issue,
          id: 'fixture-reloaded-issue',
          target: {
            repository: 'sample-owner/sample-repository',
            issueNumber: 43,
          },
        }}
      />,
    )
  })
  await flushFetch()

  expect(
    loadedLabelsState(fetcher.mock.calls.map(([url]) => requestUrl(url))),
  ).toEqual({
    options: ['security', 'server'],
    requests: ['/api/repositories/sample-owner/sample-repository/labels'],
  })
})

it.each([
  {
    name: 'a pull request draft',
    summary: {
      id: 'fixture-pr-draft',
      kind: 'pr_draft',
      target: { repository: 'sample-owner/sample-repository' },
      canSave: true,
      canFinish: true,
    } as const,
  },
  {
    name: 'an issue comment',
    summary: {
      id: 'fixture-issue-comment',
      kind: 'issue_comment',
      target: { repository: 'sample-owner/sample-repository', issueNumber: 42 },
      canSave: true,
      canFinish: true,
    } as const,
  },
  {
    name: 'a draft without a repository',
    summary: {
      id: 'fixture-document-draft',
      kind: 'draft',
      target: { path: 'docs/example.md' },
      canSave: true,
      canFinish: true,
    } as const,
  },
  { name: 'no document', summary: undefined },
])('does not fetch labels for $name', async ({ summary }) => {
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(Response.json(['security'])),
  )
  vi.stubGlobal('fetch', fetcher)
  render(summary)
  await flushFetch()

  expect(fetcher.mock.calls).toEqual([])
})

it('keeps free text entry available when loading repository labels fails', async () => {
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response('Unavailable', { status: 502 })),
  )
  vi.stubGlobal('fetch', fetcher)
  render({
    id: 'fixture-new-issue',
    kind: 'draft',
    target: { repository: 'sample-owner/sample-repository' },
    canSave: true,
    canFinish: true,
  })
  await flushFetch()

  await act(async () => {
    await page
      .getByRole('combobox', { name: 'Add label' })
      .fill('unlisted-label')
    await userEvent.keyboard('{Enter}')
  })

  expect(
    failedLoadState(fetcher.mock.calls.map(([url]) => requestUrl(url))),
  ).toEqual({
    requests: ['/api/repositories/sample-owner/sample-repository/labels'],
    changes: [['unlisted-label']],
    listIsOpen: false,
  })
})
