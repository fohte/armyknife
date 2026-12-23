import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { InboxFilterDialog } from '#components/inbox-filter-dialog'
import type { SavedInboxViewSummary } from '#saved-inbox-views'

let container: HTMLDivElement
let root: Root | null = null
let selected: string[] = []
let applied: string[] = []

const views: SavedInboxViewSummary[] = [
  {
    id: '0',
    name: 'Sample reviews',
    query: 'kind:review',
    count: 2,
    countTone: null,
  },
  {
    id: '1',
    name: 'Worker errors',
    query: 'project:worker',
    count: 1,
    countTone: 'error',
  },
]

function Harness({
  initialQuery,
  initialViews,
  mobile,
  writable,
}: {
  initialQuery: string
  initialViews: SavedInboxViewSummary[]
  mobile: boolean
  writable: boolean
}) {
  const [query, setQuery] = useState(initialQuery)
  const [savedViews, setSavedViews] = useState(initialViews)
  return (
    <InboxFilterDialog
      mobile={mobile}
      sessions={[]}
      query={query}
      savedViews={savedViews}
      onSelectSavedView={(id) => {
        selected.push(id)
      }}
      onDeleteSavedView={(id) => {
        if (writable) {
          setSavedViews((current) => current.filter((view) => view.id !== id))
        }
        return writable
      }}
      onQueryChange={setQuery}
      onApply={() => {
        applied.push(query)
      }}
      onClose={() => undefined}
    />
  )
}

function renderDialog({
  initialQuery = '',
  initialViews = views,
  mobile = false,
  writable = true,
} = {}) {
  const dialogRoot = createRoot(container)
  root = dialogRoot
  act(() => {
    dialogRoot.render(
      <Harness
        initialQuery={initialQuery}
        initialViews={initialViews}
        mobile={mobile}
        writable={writable}
      />,
    )
  })
}

function queryInput() {
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (input === null) throw new Error('Expected the filter input')
  return input
}

async function press(keys: string) {
  await act(async () => {
    await userEvent.keyboard(keys)
  })
}

async function type(value: string) {
  await act(async () => {
    await userEvent.fill(queryInput(), value)
  })
}

function click(selector: string) {
  const button = container.querySelector<HTMLButtonElement>(selector)
  if (button === null) throw new Error(`Button not found: ${selector}`)
  act(() => {
    button.click()
  })
}

function selectedField() {
  return container.querySelector('.inbox-filter-field.is-selected')?.textContent
}

function highlightedName() {
  return (
    container.querySelector(
      '.inbox-filter-view.is-highlighted .inbox-filter-view-name',
    )?.textContent ?? null
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  selected = []
  applied = []
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it.each([
  {
    name: 'an empty input',
    initialQuery: '',
    mobile: false,
    highlighted: 'Sample reviews',
  },
  {
    name: 'a filter in effect',
    initialQuery: 'kind:review',
    mobile: false,
    highlighted: null,
  },
  { name: 'iPhone', initialQuery: '', mobile: true, highlighted: null },
])(
  'opens on Views with the highlight for $name',
  ({ initialQuery, mobile, highlighted }) => {
    renderDialog({ initialQuery, mobile })

    const snapshot = () => ({
      field: selectedField(),
      highlighted: highlightedName(),
    })

    expect(snapshot()).toEqual({ field: 'Views', highlighted })
  },
)

it('moves the highlight with the arrow keys and stops at both ends', async () => {
  renderDialog()
  const highlighted: (string | null)[] = []
  for (const key of ['{ArrowDown}', '{ArrowDown}', '{ArrowUp}', '{ArrowUp}']) {
    await press(key)
    highlighted.push(highlightedName())
  }

  expect(highlighted).toEqual([
    'Worker errors',
    'Worker errors',
    'Sample reviews',
    'Sample reviews',
  ])
})

it.each([
  { key: '{ArrowDown}', highlighted: 'Sample reviews' },
  { key: '{ArrowUp}', highlighted: 'Worker errors' },
])(
  'highlights $highlighted on $key when no row is highlighted',
  async ({ key, highlighted }) => {
    renderDialog({ initialQuery: 'kind:review' })
    await press(key)

    expect(highlightedName()).toEqual(highlighted)
  },
)

it('picks the highlighted view on Enter', async () => {
  renderDialog()
  await press('{ArrowDown}{Enter}')

  const snapshot = () => ({ selected, applied })
  expect(snapshot()).toEqual({ selected: ['1'], applied: [] })
})

it('applies the input on Enter after the input was cleared', async () => {
  renderDialog({ initialQuery: 'kind:review' })
  await type('')
  await press('{Enter}')

  const snapshot = () => ({ selected, applied })
  expect(snapshot()).toEqual({ selected: [], applied: [''] })
})

it('applies typed text on Enter instead of picking a view', async () => {
  renderDialog()
  await type('sam')
  await press('{Enter}')

  const snapshot = () => ({ selected, applied })
  expect(snapshot()).toEqual({ selected: [], applied: ['sam'] })
})

it('keeps the highlight on its view when a row above it is deleted', async () => {
  renderDialog({
    initialViews: [
      ...views,
      {
        id: '2',
        name: 'Service tasks',
        query: 'repo:sample-org/service',
        count: 0,
        countTone: null,
      },
    ],
  })
  await press('{ArrowDown}')
  click('[aria-label="Delete Sample reviews view"]')

  expect(highlightedName()).toEqual('Worker errors')
})

it('ignores Enter and the arrow keys during an IME conversion', () => {
  renderDialog()
  const events = ['ArrowDown', 'Enter'].map(
    (key) =>
      new KeyboardEvent('keydown', {
        key,
        isComposing: true,
        bubbles: true,
        cancelable: true,
      }),
  )
  act(() => {
    for (const event of events) queryInput().dispatchEvent(event)
  })

  const snapshot = () => ({
    highlighted: highlightedName(),
    prevented: events.map((event) => event.defaultPrevented),
  })
  expect(snapshot()).toEqual({
    highlighted: 'Sample reviews',
    prevented: [false, true],
  })
})

it('follows the field of the typed clause and stays for other text', async () => {
  renderDialog()
  const fields: (string | undefined)[] = []
  for (const value of ['kind:', 'kind:review sam', 'sam']) {
    await type(value)
    fields.push(selectedField())
  }

  expect(fields).toEqual(['Kindkind:', 'Kindkind:', 'Kindkind:'])
})

it('keeps the highlight on its view when a delete fails', async () => {
  renderDialog({ writable: false })
  await press('{ArrowDown}')
  click('[aria-label="Delete Sample reviews view"]')

  expect(highlightedName()).toEqual('Worker errors')
})

it('shows each view with its count in the color of its sessions', () => {
  renderDialog({
    initialViews: [
      ...views,
      {
        id: '2',
        name: 'Service questions',
        query: 'kind:question',
        count: 3,
        countTone: 'needs-action',
      },
    ],
  })

  const rows = Array.from(
    container.querySelectorAll('.inbox-filter-view-select'),
    (row) => ({
      name: row.querySelector('.inbox-filter-view-name')?.textContent,
      count: row.querySelector('.inbox-filter-view-count')?.textContent,
      countClass: row.querySelector('.inbox-filter-view-count')?.className,
    }),
  )
  expect(rows).toEqual([
    {
      name: 'Sample reviews',
      count: '2',
      countClass: 'inbox-filter-view-count',
    },
    {
      name: 'Worker errors',
      count: '1',
      countClass: 'inbox-filter-view-count is-error',
    },
    {
      name: 'Service questions',
      count: '3',
      countClass: 'inbox-filter-view-count is-needs-action',
    },
  ])
})

it('moves to Project after the last view is deleted', () => {
  renderDialog()
  click('[aria-label="Delete Sample reviews view"]')
  const afterFirst = {
    field: selectedField(),
    highlighted: highlightedName(),
  }
  click('[aria-label="Delete Worker errors view"]')

  const snapshot = () => ({ afterFirst, afterLast: selectedField() })
  expect(snapshot()).toEqual({
    afterFirst: { field: 'Views', highlighted: 'Worker errors' },
    afterLast: 'Projectproject:',
  })
})
