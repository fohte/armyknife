import '#index.css'

import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { ReviewDraftSwitcher } from '#components/review-draft-switcher'

let container: HTMLDivElement
let root: Root | null = null
let selections: string[] = []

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
    title: 'Delivery checks fail on the fourth attempt',
  }),
  draft('fixture-pr-draft', 'pr_draft', {
    repository: 'example/web-app',
    branch: 'feature/retry-limit',
  }),
  draft('fixture-review-replies', 'review_replies', {
    repository: 'example/web-app',
    pullRequestNumber: 2049,
  }),
  draft('fixture-draft', 'draft', { path: 'docs/retry-plan.md' }),
]

const issueCommentName =
  'Issue comment example/web-app #412 · Delivery checks fail on the fourth attempt'
const prDraftName = 'PR draft example/web-app · feature/retry-limit'
const reviewRepliesName = 'Review replies example/web-app PR #2049'
const draftName = 'Draft docs/retry-plan.md'

function SwitcherHarness({
  summaries,
  initialId,
}: {
  summaries: readonly ReviewDocumentSummary[]
  initialId: string
}) {
  const [selectedId, setSelectedId] = useState(initialId)
  return (
    <>
      <button type="button" aria-label="Outside">
        Outside
      </button>
      <ReviewDraftSwitcher
        summaries={summaries}
        selectedId={selectedId}
        onSelect={(id) => {
          selections.push(id)
          setSelectedId(id)
        }}
      >
        <p className="fixture-body">Fixture draft body</p>
      </ReviewDraftSwitcher>
    </>
  )
}

function renderSwitcher(
  summaries: readonly ReviewDocumentSummary[],
  initialId: string,
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SwitcherHarness summaries={summaries} initialId={initialId} />,
    )
  })
}

function element(selector: string) {
  const found = container.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`Expected ${selector}`)
  return found
}

const row = () => element('.review-draft-switcher-current')

const texts = (parent: Element) =>
  Array.from(parent.children, (child) => child.textContent).filter(Boolean)

const listSnapshot = () => ({
  expanded: row().getAttribute('aria-expanded'),
  options: Array.from(
    container.querySelectorAll('[role="option"]'),
    (option) => ({
      name: option.getAttribute('aria-label'),
      text: texts(option),
      selected: option.getAttribute('aria-selected'),
    }),
  ),
  focused: document.activeElement?.getAttribute('aria-label'),
})

const closedSnapshot = () => ({
  expanded: row().getAttribute('aria-expanded'),
  listOpen: container.querySelector('[role="listbox"]') !== null,
  focused: document.activeElement?.getAttribute('aria-label'),
  selections,
})

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  selections = []
  container = document.createElement('div')
  container.style.width = '480px'
  container.style.height = '320px'
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows the position, kind, and short name of the selected draft', () => {
  renderSwitcher(mixedDrafts, 'fixture-pr-draft')

  const snapshot = () => ({
    name: row().getAttribute('aria-label'),
    text: texts(row()),
    buttons: Array.from(container.querySelectorAll('button'), (button) =>
      button.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({
    name: `2 / 4 · ${prDraftName}`,
    text: ['2 / 4', 'PR draft', 'feature/retry-limit'],
    buttons: [
      'Outside',
      `2 / 4 · ${prDraftName}`,
      'Previous draft',
      'Next draft',
    ],
  })
})

it('has no switch row for a single draft', () => {
  renderSwitcher(mixedDrafts.slice(0, 1), 'fixture-issue-comment')

  expect(element('.review-draft-switcher').innerHTML).toBe(
    '<p class="fixture-body">Fixture draft body</p>',
  )
})

it.each([
  {
    state: 'a title',
    title: { title: 'Limit delivery retries' },
    name: 'Limit delivery retries',
  },
  { state: 'an empty title', title: { title: '' }, name: 'example/web-app' },
  { state: 'no title', title: {}, name: 'example/web-app' },
])('names a new issue draft with $state', ({ title, name }) => {
  renderSwitcher(
    [
      draft('fixture-new-issue', 'draft', {
        repository: 'example/web-app',
        ...title,
      }),
      ...mixedDrafts,
    ],
    'fixture-new-issue',
  )

  expect(texts(row())).toEqual(['1 / 5', 'New issue', name])
})

it('lists every draft over the body and focuses the selected one', async () => {
  renderSwitcher(mixedDrafts, 'fixture-pr-draft')
  const bodyTop = () => element('.fixture-body').getBoundingClientRect().top
  const closedBodyTop = bodyTop()

  await act(async () => userEvent.click(row()))

  const snapshot = () => ({
    ...listSnapshot(),
    bodyMoved: bodyTop() - closedBodyTop,
  })
  expect(snapshot()).toEqual({
    expanded: 'true',
    options: [
      {
        name: issueCommentName,
        text: ['Issue comment', '#412'],
        selected: 'false',
      },
      {
        name: prDraftName,
        text: ['PR draft', 'feature/retry-limit'],
        selected: 'true',
      },
      {
        name: reviewRepliesName,
        text: ['Review replies', 'PR #2049'],
        selected: 'false',
      },
      {
        name: draftName,
        text: ['Draft', 'retry-plan.md'],
        selected: 'false',
      },
    ],
    focused: prDraftName,
    bodyMoved: 0,
  })
})

it('switches to the chosen draft and returns focus to the row', async () => {
  renderSwitcher(mixedDrafts, 'fixture-pr-draft')

  await act(async () => userEvent.click(row()))
  await act(async () =>
    userEvent.click(element(`[role="option"][aria-label="${draftName}"]`)),
  )

  expect(closedSnapshot()).toEqual({
    expanded: 'false',
    listOpen: false,
    focused: `4 / 4 · ${draftName}`,
    selections: ['fixture-draft'],
  })
})

it.each([
  {
    way: 'pressing the row again',
    close: () => userEvent.click(row()),
    focused: `2 / 4 · ${prDraftName}`,
  },
  {
    way: 'pressing outside the list',
    close: () => userEvent.click(element('[aria-label="Outside"]')),
    focused: 'Outside',
  },
  {
    way: 'pressing Escape',
    close: () => userEvent.keyboard('{Escape}'),
    focused: `2 / 4 · ${prDraftName}`,
  },
])('closes the list without switching by $way', async ({ close, focused }) => {
  renderSwitcher(mixedDrafts, 'fixture-pr-draft')

  await act(async () => userEvent.click(row()))
  await act(async () => close())

  expect(closedSnapshot()).toEqual({
    expanded: 'false',
    listOpen: false,
    focused,
    selections: [],
  })
})

it('keeps focus in the list after pressing its padding and closes with Escape', async () => {
  renderSwitcher(mixedDrafts, 'fixture-pr-draft')

  await act(async () => userEvent.click(row()))
  await act(async () =>
    userEvent.click(element('[role="listbox"]'), {
      position: { x: 8, y: 1 },
    }),
  )

  expect(listSnapshot()).toEqual({
    expanded: 'true',
    options: [
      {
        name: issueCommentName,
        text: ['Issue comment', '#412'],
        selected: 'false',
      },
      {
        name: prDraftName,
        text: ['PR draft', 'feature/retry-limit'],
        selected: 'true',
      },
      {
        name: reviewRepliesName,
        text: ['Review replies', 'PR #2049'],
        selected: 'false',
      },
      {
        name: draftName,
        text: ['Draft', 'retry-plan.md'],
        selected: 'false',
      },
    ],
    focused: prDraftName,
  })

  await act(async () => userEvent.keyboard('{Escape}'))

  expect(closedSnapshot()).toEqual({
    expanded: 'false',
    listOpen: false,
    focused: `2 / 4 · ${prDraftName}`,
    selections: [],
  })
})

// The list renders when `act` exits, so the keys that use it need their own call.
async function openWithKey(key: string) {
  row().focus()
  await act(async () => userEvent.keyboard(key))
}

it.each(['{Enter}', ' ', '{ArrowDown}', '{ArrowUp}'])(
  'opens the list on the selected draft with the "%s" key',
  async (key) => {
    renderSwitcher(mixedDrafts, 'fixture-pr-draft')

    await openWithKey(key)

    const snapshot = () => ({
      expanded: row().getAttribute('aria-expanded'),
      focused: document.activeElement?.getAttribute('aria-label'),
    })
    expect(snapshot()).toEqual({ expanded: 'true', focused: prDraftName })
  },
)

it.each([
  { keys: '{ArrowDown}', focused: reviewRepliesName },
  { keys: '{ArrowUp}', focused: issueCommentName },
  { keys: '{End}', focused: draftName },
  { keys: '{End}{ArrowDown}', focused: issueCommentName },
  { keys: '{Home}{ArrowUp}', focused: draftName },
])('moves through the open list with $keys', async ({ keys, focused }) => {
  renderSwitcher(mixedDrafts, 'fixture-pr-draft')
  await openWithKey('{Enter}')

  await act(async () => userEvent.keyboard(keys))

  expect(document.activeElement?.getAttribute('aria-label')).toBe(focused)
})

it.each([
  {
    action: 'chooses with Enter',
    keys: '{ArrowDown}{Enter}',
    focused: `3 / 4 · ${reviewRepliesName}`,
    selected: ['fixture-review-replies'],
  },
  {
    action: 'leaves the list with Tab',
    keys: '{Tab}',
    focused: 'Previous draft',
    selected: [],
  },
])(
  'closes the list when the keyboard $action',
  async ({ keys, focused, selected }) => {
    renderSwitcher(mixedDrafts, 'fixture-pr-draft')
    await openWithKey('{Enter}')

    await act(async () => userEvent.keyboard(keys))

    expect(closedSnapshot()).toEqual({
      expanded: 'false',
      listOpen: false,
      focused,
      selections: selected,
    })
  },
)

it.each([
  {
    from: 'fixture-pr-draft',
    button: 'Previous draft',
    to: 'fixture-issue-comment',
  },
  {
    from: 'fixture-pr-draft',
    button: 'Next draft',
    to: 'fixture-review-replies',
  },
  {
    from: 'fixture-issue-comment',
    button: 'Previous draft',
    to: 'fixture-draft',
  },
  { from: 'fixture-draft', button: 'Next draft', to: 'fixture-issue-comment' },
])(
  'moves from $from to $to with the $button button',
  async ({ from, button, to }) => {
    renderSwitcher(mixedDrafts, from)

    await act(async () => userEvent.click(element(`[aria-label="${button}"]`)))

    expect(selections).toEqual([to])
  },
)

it('scrolls a list that is longer than the panel to its last draft', async () => {
  renderSwitcher(
    Array.from({ length: 24 }, (_, index) =>
      draft(`fixture-many-${String(index)}`, 'issue_comment', {
        issueNumber: 400 + index,
      }),
    ),
    'fixture-many-0',
  )

  await act(async () => userEvent.click(row()))
  await act(async () => userEvent.keyboard('{End}'))

  const list = element('[role="listbox"]')
  const bottom = (target: Element) => target.getBoundingClientRect().bottom
  const last = element('[role="option"]:last-child')
  const snapshot = () => ({
    listInsidePanel: bottom(list) <= bottom(element('.review-draft-switcher')),
    listScrolls: list.scrollHeight > list.clientHeight,
    lastInsideList: bottom(last) <= bottom(list),
    focused: document.activeElement === last,
  })
  expect(snapshot()).toEqual({
    listInsidePanel: true,
    listScrolls: true,
    lastInsideList: true,
    focused: true,
  })
})
