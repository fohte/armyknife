import type { ComponentProps } from 'react'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { MergeBand } from '#components/merge-band'
import type { PullRequest } from '#types'

type MergeBandRow = ComponentProps<typeof MergeBand>['rows'][number]

const pullRequest: PullRequest = {
  number: 42,
  state: 'Open',
  owner: 'example-org',
  repo: 'example-service',
  title: 'Show delivery status in the session header',
  headSha: 'fixture-head-sha',
  ciState: 'Successful',
  isCurrentBranch: true,
}

const numbered = (
  number: number,
  status: MergeBandRow['status'] = 'ready',
  extra: { error?: string; canRetry?: boolean } = {},
): MergeBandRow => ({
  pullRequest: { ...pullRequest, number },
  status,
  ...extra,
})

const detail = (number: number) =>
  `example-org/example-service#${String(number)} Show delivery status in the session header`

let container: HTMLDivElement
let root: Root | null = null

function render(rows: readonly MergeBandRow[], isMobile = false) {
  const onMerge = vi.fn()
  const onRetry = vi.fn()
  act(() => {
    root?.render(
      <MergeBand
        rows={rows}
        repo="example-org/example-service"
        isMobile={isMobile}
        onMerge={onMerge}
        onRetry={onRetry}
      />,
    )
  })
  return { onMerge, onRetry }
}

function click(selector: string) {
  act(() => {
    container.querySelector<HTMLButtonElement>(selector)?.click()
  })
}

function band() {
  const line = container.querySelector('.merge-band-line')
  return {
    expanded: line?.getAttribute('aria-expanded') ?? null,
    counts: Array.from(
      container.querySelectorAll('.merge-band-count strong'),
      (count) => count.textContent,
    ),
    first:
      container.querySelector('.merge-band-first')?.textContent ?? undefined,
    rows: container.querySelectorAll('.merge-band-row').length,
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it.each([
  {
    description: 'one state on a desktop',
    rows: [numbered(42), numbered(43)],
    isMobile: false,
    counts: ['2 ready to merge'],
    first: detail(42),
  },
  {
    description: 'one state on a phone',
    rows: [numbered(42), numbered(43)],
    isMobile: true,
    counts: ['2 ready to merge'],
    first: detail(42),
  },
  {
    description: 'every state on a desktop',
    rows: [
      numbered(42, 'queued'),
      numbered(43, 'merging'),
      numbered(44),
      numbered(45, 'mergeFailed'),
    ],
    isMobile: false,
    counts: ['1 failed', '1 ready to merge', '1 merging', '1 queued'],
    first: undefined,
  },
  {
    description: 'two states on a phone',
    rows: [numbered(42), numbered(43, 'mergeFailed')],
    isMobile: true,
    counts: ['1 failed', '1 ready'],
    first: undefined,
  },
])(
  'folds several pull requests into one line for $description',
  ({ rows, isMobile, counts, first }) => {
    render(rows, isMobile)

    expect(band()).toEqual({ expanded: 'false', counts, first, rows: 0 })
  },
)

it.each([
  { status: 'ready', heading: 'Ready to merge', action: 'Merge' },
  { status: 'merging', heading: 'Merging…', action: 'Merging…' },
  { status: 'queued', heading: 'In the merge queue', action: 'Queued' },
] as const)(
  'keeps a single $status pull request in the two-line form',
  ({ status, heading, action }) => {
    render([numbered(42, status)])

    const single = () => ({
      heading: container.querySelector('.merge-band-heading strong')
        ?.textContent,
      detail: container.querySelector('.merge-band-detail')?.textContent,
      action: container.querySelector('button')?.textContent,
    })
    expect(single()).toEqual({ heading, detail: detail(42), action })
  },
)

it('closes the list when the line is pressed again', () => {
  render([numbered(42), numbered(43)])
  click('.merge-band-line')
  click('.merge-band-line')

  expect(band()).toEqual({
    expanded: 'false',
    counts: ['2 ready to merge'],
    first: detail(42),
    rows: 0,
  })
})

it('lists failed pull requests first, with a control only when one can be used', () => {
  render([
    numbered(42),
    numbered(43, 'merging'),
    numbered(44, 'mergeFailed', { error: 'The base branch changed.' }),
    numbered(45, 'mergeFailed', { error: 'CI failed', canRetry: false }),
    numbered(46, 'queued'),
  ])
  click('.merge-band-line')

  const listed = () =>
    Array.from(container.querySelectorAll('.merge-band-row'), (row) => {
      const link = row.querySelector('a')
      const button = row.querySelector('button')
      return {
        link: {
          text: link?.textContent,
          href: link?.getAttribute('href'),
          target: link?.target,
        },
        failure:
          row.querySelector('.merge-band-failure')?.textContent ?? undefined,
        action:
          button === null
            ? null
            : {
                label: button.textContent,
                disabled: button.disabled,
                ariaLabel: button.getAttribute('aria-label'),
              },
      }
    })
  const link = (number: number) => ({
    text: detail(number),
    href: `https://github.com/example-org/example-service/pull/${String(number)}`,
    target: '_blank',
  })
  expect(listed()).toEqual([
    {
      link: link(44),
      failure: 'Merge failed The base branch changed.',
      action: {
        label: 'Retry',
        disabled: false,
        ariaLabel: 'Retry merging PR #44',
      },
    },
    { link: link(45), failure: 'Merge failed CI failed', action: null },
    {
      link: link(42),
      failure: undefined,
      action: {
        label: 'Merge',
        disabled: false,
        ariaLabel: 'Merge PR #42 in example-org/example-service',
      },
    },
    {
      link: link(43),
      failure: undefined,
      action: {
        label: 'Merging…',
        disabled: true,
        ariaLabel: 'Merging… PR #43',
      },
    },
    {
      link: link(46),
      failure: undefined,
      action: {
        label: 'Queued',
        disabled: true,
        ariaLabel: 'Queued PR #46',
      },
    },
  ])
})

it('keeps the list open while rows change, and folds again after one is left', () => {
  render([numbered(42), numbered(43)])
  click('.merge-band-line')
  const seen = [
    [numbered(42, 'mergeFailed'), numbered(43), numbered(44)],
    [numbered(43)],
    [numbered(43), numbered(44)],
  ].map((rows) => {
    render(rows)
    return band()
  })

  expect(seen).toEqual([
    {
      expanded: 'true',
      counts: ['1 failed', '2 ready to merge'],
      first: undefined,
      rows: 3,
    },
    { expanded: null, counts: [], first: undefined, rows: 1 },
    {
      expanded: 'false',
      counts: ['2 ready to merge'],
      first: detail(43),
      rows: 0,
    },
  ])
})

it('stays closed when a merge fails and pull requests are added', () => {
  render([numbered(42), numbered(43)])
  render([numbered(42, 'mergeFailed'), numbered(43), numbered(44)])

  expect(band()).toEqual({
    expanded: 'false',
    counts: ['1 failed', '2 ready to merge'],
    first: undefined,
    rows: 0,
  })
})

it('sends the selected pull request to the matching action', () => {
  const { onMerge, onRetry } = render([
    numbered(42),
    numbered(43, 'mergeFailed'),
  ])
  click('.merge-band-line')

  click('[aria-label^="Merge PR #42"]')
  click('[aria-label="Retry merging PR #43"]')

  const callbackCalls = () => ({
    merge: onMerge.mock.calls,
    retry: onRetry.mock.calls,
  })
  expect(callbackCalls()).toEqual({
    merge: [[pullRequest]],
    retry: [[{ ...pullRequest, number: 43 }]],
  })
})
