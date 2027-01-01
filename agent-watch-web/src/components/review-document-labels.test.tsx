import '#components/review-document-preview.css'
import '#index.css'

import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ReviewDocumentLabels } from '#components/review-document-labels'

let container: HTMLDivElement
let root: Root | null = null
const changes: string[][] = []
let parentKeyEvents: string[] = []

function Harness({
  suggestions,
  initialInputValue = '',
  size = 'desktop',
}: {
  suggestions: readonly string[]
  initialInputValue?: string
  size?: 'desktop' | 'phone'
}) {
  const [labels, setLabels] = useState(['settings'])
  return (
    <div
      className="session-review-panel"
      data-size={size}
      onKeyDown={(event) => {
        parentKeyEvents.push(event.key)
      }}
    >
      <div className="review-document-panel" data-view="edit">
        <section className="review-document-frontmatter review-document-issue-frontmatter">
          <h2>FRONTMATTER</h2>
          <dl className="review-document-issue-fields">
            <dt>Labels</dt>
            <dd className="review-document-issue-labels">
              <ReviewDocumentLabels
                disabled={false}
                initialInputValue={initialInputValue}
                labels={labels}
                suggestions={suggestions}
                onChange={(nextLabels) => {
                  changes.push(nextLabels)
                  setLabels(nextLabels)
                }}
              />
            </dd>
            <dt>Assignees</dt>
            <dd className="review-document-issue-assignees">
              <button
                className="review-document-issue-add-button"
                type="button"
                aria-label="Add assignee"
              >
                + Add assignee
              </button>
            </dd>
          </dl>
        </section>
      </div>
    </div>
  )
}

function render(
  suggestions: readonly string[],
  initialInputValue = '',
  size: 'desktop' | 'phone' = 'desktop',
) {
  root = createRoot(container)
  act(() =>
    root?.render(
      <Harness
        initialInputValue={initialInputValue}
        size={size}
        suggestions={suggestions}
      />,
    ),
  )
}

function suggestionState() {
  const input = container.querySelector('[role="combobox"]')
  const firstOption = container.querySelector('[role="option"]')
  const selectedOption = container.querySelector(
    '[role="option"][aria-selected="true"]',
  )
  return {
    options: Array.from(container.querySelectorAll('[role="option"]')).map(
      (option) => option.textContent,
    ),
    expanded: input?.getAttribute('aria-expanded'),
    activeOptionMatchesFirstOption:
      input?.getAttribute('aria-activedescendant') === firstOption?.id,
    selectedOption: selectedOption?.textContent,
  }
}

function eventState() {
  return {
    changes,
    listIsOpen: container.querySelector('[role="listbox"]') !== null,
    parentKeyEvents,
  }
}

function addedLabelState() {
  const input = container.querySelector<HTMLInputElement>('[role="combobox"]')
  return {
    changes,
    input: input?.value,
    hasFocus: document.activeElement === input,
  }
}

function tabState() {
  return {
    changes,
    activeLabel: document.activeElement?.getAttribute('aria-label'),
    listIsOpen: container.querySelector('[role="listbox"]') !== null,
  }
}

function scrollableTabState(optionCount: number, listIsScrollable: boolean) {
  return {
    optionCount,
    listIsScrollable,
    ...tabState(),
  }
}

function enteredState(options: Array<string | null>) {
  return { options, changes }
}

function computedLabelInputStyle() {
  const input = container.querySelector<HTMLInputElement>('[role="combobox"]')
  if (input === null) return null
  const style = getComputedStyle(input)
  return {
    borderColor: style.borderColor,
    backgroundColor: style.backgroundColor,
    fontSize: style.fontSize,
    width: style.width,
    minWidth: style.minWidth,
  }
}

function labelInputStylePair(idle: unknown, focused: unknown) {
  return { idle, focused }
}

function paddingClickState() {
  return {
    changes,
    input:
      container.querySelector<HTMLInputElement>('[role="combobox"]')?.value,
    hasFocus:
      document.activeElement ===
      container.querySelector<HTMLInputElement>('[role="combobox"]'),
    listIsOpen: container.querySelector('[role="listbox"]') !== null,
  }
}

beforeEach(() => {
  changes.length = 0
  parentKeyEvents = []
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

it('keeps the given order among equal matches and excludes selected labels', () => {
  render(
    ['web-server', 'Security', 'service-worker', 'server', 'settings'],
    ' se ',
  )

  expect(suggestionState()).toEqual({
    options: ['web-server', 'Security', 'service-worker', 'server'],
    expanded: 'true',
    activeOptionMatchesFirstOption: true,
    selectedOption: 'web-server',
  })
})

it.each([
  {
    name: 'finds a label with the words in another order',
    suggestions: ['bug report', 'documentation'],
    query: 'report bug',
    options: ['bug report'],
    added: 'bug report',
  },
  {
    name: 'does not suggest a label that only a typo would find',
    suggestions: ['size/M', 'size/L'],
    query: 'size/S',
    options: [],
    added: 'size/S',
  },
  {
    name: 'suggests nothing for separators alone',
    suggestions: ['bug-report', 'documentation'],
    query: '-',
    options: [],
    added: '-',
  },
  {
    name: 'excludes a selected label written in another case',
    suggestions: ['Settings', 'setup'],
    query: 'set',
    options: ['setup'],
    added: 'setup',
  },
  {
    name: 'puts a stronger match first',
    suggestions: ['observability', 'server'],
    query: 'ser',
    options: ['server', 'observability'],
    added: 'server',
  },
  {
    name: 'keeps a letter typed after kana as part of the input',
    suggestions: ['グループa'],
    query: 'グループb',
    options: [],
    added: 'グループb',
  },
  {
    name: 'does not read a word ending in a symbol as the word without it',
    suggestions: ['ci', 'chore'],
    query: 'C#',
    options: [],
    added: 'C#',
  },
  {
    name: 'does not read a word starting with a symbol as the word without it',
    suggestions: ['network'],
    query: '.net',
    options: [],
    added: '.net',
  },
  {
    name: 'suggests only labels that contain the symbol of a typed word',
    suggestions: ['ci', 'C#'],
    query: 'c#',
    options: ['C#'],
    added: 'C#',
  },
])('$name', async ({ suggestions, query, options, added }) => {
  render(suggestions)
  await act(async () => {
    await page.getByRole('combobox', { name: 'Add label' }).fill(query)
  })
  const suggested = suggestionState().options
  await act(async () => {
    await userEvent.keyboard('{Enter}')
  })

  expect(enteredState(suggested)).toEqual({
    options,
    changes: [['settings', added]],
  })
})

it('wraps keyboard selection, adds the active suggestion, and keeps input focus', async () => {
  render(['security', 'server'])
  const input = page.getByRole('combobox', { name: 'Add label' })
  await act(async () => {
    await input.fill('se')
    await userEvent.keyboard('{ArrowUp}{ArrowDown}{ArrowUp}{Enter}')
  })

  expect(addedLabelState()).toEqual({
    changes: [['settings', 'server']],
    input: '',
    hasFocus: true,
  })
})

it('adds a clicked suggestion without adding the draft query on blur', async () => {
  render(['security', 'server'])
  await act(async () => {
    await page.getByRole('combobox', { name: 'Add label' }).fill('sec')
    await page.getByRole('option', { name: 'security' }).click()
  })

  expect(addedLabelState()).toEqual({
    changes: [['settings', 'security']],
    input: '',
    hasFocus: true,
  })
})

it('keeps the next field as the Tab destination while suggestions are open', async () => {
  render(
    Array.from({ length: 9 }, (_, index) => `security-${String(index + 1)}`),
  )
  await act(async () => {
    await page.getByRole('combobox', { name: 'Add label' }).fill('sec')
  })
  const listbox = container.querySelector<HTMLElement>('[role="listbox"]')
  const optionCount = container.querySelectorAll('[role="option"]').length
  const listIsScrollable =
    listbox !== null && listbox.scrollHeight > listbox.clientHeight
  await act(async () => {
    await userEvent.keyboard('{Tab}')
  })

  expect(scrollableTabState(optionCount, listIsScrollable)).toEqual({
    optionCount: 9,
    listIsScrollable: true,
    changes: [['settings', 'sec']],
    activeLabel: 'Add assignee',
    listIsOpen: false,
  })
})

it('keeps the query when the pointer presses the suggestion list padding', async () => {
  render(['security', 'server'])
  await act(async () => {
    await page.getByRole('combobox', { name: 'Add label' }).fill('sec')
    await page.getByRole('listbox').click({ position: { x: 2, y: 2 } })
  })

  expect(paddingClickState()).toEqual({
    changes: [],
    input: 'sec',
    hasFocus: true,
    listIsOpen: true,
  })
})

it('closes suggestions on Escape without bubbling and adds free text on the next Enter', async () => {
  render(['security'])
  await act(async () => {
    await page.getByRole('combobox', { name: 'Add label' }).fill('sec')
    await userEvent.keyboard('{Escape}{Enter}')
  })

  expect(eventState()).toEqual({
    changes: [['settings', 'sec']],
    listIsOpen: false,
    parentKeyEvents: ['Enter'],
  })
})

it('reopens suggestions when the input changes after Escape', async () => {
  render(['security', 'server'])
  await act(async () => {
    const input = page.getByRole('combobox', { name: 'Add label' })
    await input.fill('se')
    await userEvent.keyboard('{ArrowDown}')
    await userEvent.keyboard('{Escape}')
    await input.fill('s')
  })

  expect(suggestionState()).toEqual({
    options: ['security', 'server'],
    expanded: 'true',
    activeOptionMatchesFirstOption: true,
    selectedOption: 'security',
  })
})

it.each([
  { name: 'the composition flag', isComposing: true, keyCode: 0 },
  { name: 'the legacy composition key code', isComposing: false, keyCode: 229 },
])('ignores Enter during IME composition signaled by $name', async (signal) => {
  render(['security'])
  await act(async () => {
    await page.getByRole('combobox', { name: 'Add label' }).fill('sec')
  })
  const input = container.querySelector('[role="combobox"]')
  act(() => {
    input?.dispatchEvent(
      new KeyboardEvent('keydown', {
        bubbles: true,
        cancelable: true,
        isComposing: signal.isComposing,
        keyCode: signal.keyCode,
        key: 'Enter',
      }),
    )
  })

  expect(eventState()).toEqual({
    changes: [],
    listIsOpen: true,
    parentKeyEvents: ['Enter'],
  })
})

it('adds free text with Enter when there are no suggestions', async () => {
  render([])
  await act(async () => {
    await page
      .getByRole('combobox', { name: 'Add label' })
      .fill('unlisted-label')
    await userEvent.keyboard('{Enter}')
  })

  expect(changes).toEqual([['settings', 'unlisted-label']])
})

it('uses the desktop label colors when idle and focused', () => {
  render(['security'])
  const idleStyle = computedLabelInputStyle()
  act(() => {
    container.querySelector<HTMLInputElement>('[role="combobox"]')?.focus()
  })

  expect(labelInputStylePair(idleStyle, computedLabelInputStyle())).toEqual({
    idle: {
      borderColor: 'rgb(63, 63, 70)',
      backgroundColor: 'rgb(10, 10, 10)',
      fontSize: '12px',
      width: '120px',
      minWidth: '100px',
    },
    focused: {
      borderColor: 'rgb(250, 250, 250)',
      backgroundColor: 'rgb(10, 10, 10)',
      fontSize: '12px',
      width: '120px',
      minWidth: '100px',
    },
  })
})

it('uses the desktop bright border for an expanded suggestion list without focus', () => {
  render(['security'], 'se')

  expect(computedLabelInputStyle()).toEqual({
    borderColor: 'rgb(250, 250, 250)',
    backgroundColor: 'rgb(10, 10, 10)',
    fontSize: '12px',
    width: '120px',
    minWidth: '100px',
  })
})

it('keeps the phone label input at 16px and 96px wide', () => {
  render(['security'], 'se', 'phone')

  expect(computedLabelInputStyle()).toEqual({
    borderColor: 'rgb(250, 250, 250)',
    backgroundColor: 'rgb(10, 10, 10)',
    fontSize: '16px',
    width: '96px',
    minWidth: '0px',
  })
})
