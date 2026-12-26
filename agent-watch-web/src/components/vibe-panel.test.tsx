import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { VibePanel } from '#components/vibe-panel'
import type { VibeMode } from '#types'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

function shownText() {
  return {
    heading: container.querySelector('h2')?.textContent,
    body: container.querySelector('p')?.textContent,
    buttons: Array.from(
      container.querySelectorAll('button'),
      (button) => button.textContent,
    ),
  }
}

const cases: {
  name: string
  mode: VibeMode
  repo: string
  heading: string
  body: string
  buttons: string[]
}[] = [
  {
    name: 'on for this session only',
    mode: { mode: 'enabled' },
    repo: 'example/service',
    heading: 'Vibe mode is on',
    body: 'This session may merge PRs and submit without human review in example/service. Child sessions it launches while vibe mode is on inherit it.',
    buttons: ['Cancel', 'Turn off'],
  },
  {
    name: 'on for this session and a parent',
    mode: { mode: 'enabled', parentTitle: 'Sample parent' },
    repo: 'example/service',
    heading: 'Vibe mode is on',
    body: 'Set on this session. Sample parent also has it on, so after you turn it off here it stays on (inherited).',
    buttons: ['Cancel', 'Turn off here'],
  },
  {
    name: 'inherited',
    mode: { mode: 'inherited', parentTitle: 'Sample parent' },
    repo: 'example/service',
    heading: 'Vibe mode is on · inherited',
    body: 'Inherited from the parent session Sample parent. Turn it on here too to keep it on after that session turns it off.',
    buttons: ['Cancel', 'Turn on here'],
  },
  {
    name: 'off',
    mode: { mode: 'disabled' },
    repo: 'example/service',
    heading: 'Vibe mode is off',
    body: 'Turn it on to let this session merge PRs and submit without human review in example/service. Child sessions it launches while vibe mode is on inherit it.',
    buttons: ['Cancel', 'Turn on'],
  },
  {
    name: 'off without a repository name',
    mode: { mode: 'disabled' },
    repo: '',
    heading: 'Vibe mode is off',
    body: 'Turn it on to let this session merge PRs and submit without human review in this repository. Child sessions it launches while vibe mode is on inherit it.',
    buttons: ['Cancel', 'Turn on'],
  },
  {
    name: 'unavailable',
    mode: { mode: 'repo_disabled' },
    repo: 'example/service',
    heading: 'Vibe mode is unavailable',
    body: 'example/service does not allow vibe mode, so it cannot be turned on here. Change the repository setting to allow it.',
    buttons: ['Close'],
  },
  {
    name: 'unavailable without a repository name',
    mode: { mode: 'repo_disabled' },
    repo: '',
    heading: 'Vibe mode is unavailable',
    body: 'This repository does not allow vibe mode, so it cannot be turned on here. Change the repository setting to allow it.',
    buttons: ['Close'],
  },
]

it.each(cases)(
  'describes vibe mode that is $name',
  ({ mode, repo, heading, body, buttons }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <VibePanel
          mode={mode}
          repo={repo}
          onClose={() => undefined}
          onChange={() => undefined}
        />,
      )
    })

    expect(shownText()).toEqual({ heading, body, buttons })
  },
)
