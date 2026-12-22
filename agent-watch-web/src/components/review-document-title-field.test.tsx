import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it } from 'vitest'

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

it.each([
  {
    name: 'one line break',
    initialValue: 'left right',
    value: 'left\nright',
    caret: 5,
    expectedValue: 'left right',
  },
  {
    name: 'multiple line breaks',
    initialValue: 'left right',
    value: 'left\nmiddle\r\nright',
    caret: 12,
    expectedValue: 'left middle right',
  },
  {
    name: 'no line breaks',
    initialValue: 'left right',
    value: 'left new right',
    caret: 9,
    expectedValue: 'left new right',
  },
])(
  'preserves the caret after inserting pasted text with $name',
  ({ initialValue, value, caret, expectedValue }) => {
    function StatefulTitleField() {
      const [title, setTitle] = useState(initialValue)

      return (
        <ReviewDocumentTitleField
          label="PR title"
          ariaLabel="Draft title"
          value={title}
          disabled={false}
          onChange={setTitle}
        />
      )
    }

    root = createRoot(container)
    act(() => root?.render(<StatefulTitleField />))
    const field = container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )
    if (field === null) throw new Error('The title field was not rendered.')

    act(() => {
      Object.getOwnPropertyDescriptor(
        HTMLTextAreaElement.prototype,
        'value',
      )?.set?.call(field, value)
      field.setSelectionRange(caret, caret)
      field.dispatchEvent(new Event('input', { bubbles: true }))
    })

    const snapshot = () => ({
      value: field.value,
      selectionStart: field.selectionStart,
      selectionEnd: field.selectionEnd,
    })
    const expected = {
      value: expectedValue,
      selectionStart: caret,
      selectionEnd: caret,
    }
    expect(snapshot()).toEqual(expected)
  },
)

it.each([
  { name: 'outside composition', isComposing: false, defaultPrevented: true },
  { name: 'during composition', isComposing: true, defaultPrevented: false },
])(
  'handles Enter according to the composition state $name',
  ({ isComposing, defaultPrevented }) => {
    root = createRoot(container)
    act(() =>
      root?.render(
        <ReviewDocumentTitleField
          label="PR title"
          ariaLabel="Draft title"
          value="Fixture title"
          disabled={false}
          onChange={() => undefined}
        />,
      ),
    )
    const field = container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )
    if (field === null) throw new Error('The title field was not rendered.')
    const event = new KeyboardEvent('keydown', {
      key: 'Enter',
      isComposing,
      bubbles: true,
      cancelable: true,
    })

    act(() => {
      field.dispatchEvent(event)
    })

    const snapshot = () => ({ defaultPrevented: event.defaultPrevented })
    expect(snapshot()).toEqual({ defaultPrevented })
  },
)
