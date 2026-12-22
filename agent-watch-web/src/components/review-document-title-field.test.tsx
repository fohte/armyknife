import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ReviewDocumentTitleField } from '#components/review-document-title-field'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
})

it('replaces line breaks with spaces in the title change', () => {
  const onChange = vi.fn()
  root = createRoot(container)
  act(() =>
    root?.render(
      <ReviewDocumentTitleField
        label="PR title"
        ariaLabel="Draft title"
        value="First line"
        disabled={false}
        onChange={onChange}
      />,
    ),
  )
  const field = container.querySelector<HTMLTextAreaElement>(
    'textarea[aria-label="Draft title"]',
  )
  if (field === null) throw new Error('The title field was not rendered.')

  act(() => {
    Object.getOwnPropertyDescriptor(
      HTMLTextAreaElement.prototype,
      'value',
    )?.set?.call(field, 'First line\nSecond line\r\nThird line')
    field.dispatchEvent(new Event('input', { bubbles: true }))
  })

  expect(onChange.mock.calls).toEqual([['First line Second line Third line']])
})
