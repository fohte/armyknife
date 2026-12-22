import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  createSessionElapsedStore,
  SessionElapsedStartedAtProvider,
  SessionElapsedStoreProvider,
  useSessionElapsedStartedAt,
} from '#components/session-elapsed-context'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
})

function ElapsedStartProbe() {
  const startedAt = useSessionElapsedStartedAt('session-tree')
  return <output>{startedAt}</output>
}

afterEach(() => {
  if (root !== null) {
    act(() => root?.unmount())
    root = null
  }
  container.remove()
  vi.unstubAllGlobals()
})

it('prefers the tree snapshot anchor over the live session feed anchor', () => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  const store = createSessionElapsedStore()
  store.setStartedAt('session-tree', 1_000)

  act(() => {
    root?.render(
      <SessionElapsedStoreProvider store={store}>
        <SessionElapsedStartedAtProvider value={2_000}>
          <ElapsedStartProbe />
        </SessionElapsedStartedAtProvider>
      </SessionElapsedStoreProvider>,
    )
  })

  expect(container.querySelector('output')?.textContent).toBe('2000')
})
