import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { useDismissableLayer } from '#components/use-dismissable-layer'

const NO_REFS: [] = []

function Layer({ onOpenChange }: { onOpenChange: (open: boolean) => void }) {
  useDismissableLayer(true, onOpenChange, NO_REFS)
  return null
}

function pressEscape(init: KeyboardEventInit = {}) {
  act(() => {
    document.body.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, ...init }),
    )
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
})

afterEach(() => {
  vi.unstubAllGlobals()
})

it.each([
  { name: 'while composing', init: { isComposing: true } },
  { name: 'that confirms a composition', init: { keyCode: 229 } },
])('dismisses on Escape but not on one $name', ({ init }) => {
  const onOpenChange = vi.fn()
  const root = createRoot(document.createElement('div'))
  act(() => {
    root.render(<Layer onOpenChange={onOpenChange} />)
  })

  pressEscape(init)
  const afterImeEscape = [...onOpenChange.mock.calls]
  pressEscape()

  const snapshot = () => ({
    afterImeEscape,
    afterEscape: onOpenChange.mock.calls,
  })
  expect(snapshot()).toEqual({ afterImeEscape: [], afterEscape: [[false]] })

  act(() => {
    root.unmount()
  })
})
