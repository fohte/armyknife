import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { IssueFrontmatter } from '#components/review-document-preview/issue-frontmatter'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

function addField() {
  return container.querySelector<HTMLInputElement>(
    'input[aria-label="Add assignee"]',
  )
}

function press(key: string, init: KeyboardEventInit = {}) {
  act(() => {
    addField()?.dispatchEvent(
      new KeyboardEvent('keydown', { key, bubbles: true, ...init }),
    )
  })
}

it.each([
  { name: 'while composing', init: { isComposing: true } },
  { name: 'that confirm a composition', init: { keyCode: 229 } },
])('ignores Escape and Enter $name', async ({ init }) => {
  const onChange = vi.fn()
  root = createRoot(container)
  act(() => {
    root?.render(
      <IssueFrontmatter
        frontmatter={{ title: 'Fixture issue' }}
        relatedIssueTitles={{}}
        labelSuggestions={[]}
        showMilestone={false}
        disabled={false}
        onChange={onChange}
      />,
    )
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>('button[aria-label="Add assignee"]')
      ?.click()
  })
  await act(async () => {
    await userEvent.fill(addField() ?? document.body, 'sample-maintainer')
  })
  const state = () => ({
    value: addField()?.value ?? null,
    changes: [...onChange.mock.calls],
  })

  press('Escape', init)
  press('Enter', init)
  const afterImeKeys = state()
  press('Escape')

  const snapshot = () => ({ afterImeKeys, afterEscape: state() })
  expect(snapshot()).toEqual({
    afterImeKeys: { value: 'sample-maintainer', changes: [] },
    afterEscape: { value: null, changes: [] },
  })
})
