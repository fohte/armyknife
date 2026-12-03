import { ok } from 'neverthrow'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { useCommandPaletteController } from '#command-palette-controller'
import type { SessionOperation } from '#session-operation-types'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null
let controller: ReturnType<typeof useCommandPaletteController> | null = null

type ControllerOptions = Parameters<typeof useCommandPaletteController>[0]

type HarnessProps = {
  sessions: readonly Session[]
  runOperation: ControllerOptions['runOperation']
}

function ControllerHarness({ sessions, runOperation }: HarnessProps) {
  controller = useCommandPaletteController({
    sessions,
    requestComposerFocus: () => undefined,
    navigate: () => undefined,
    navigateToMessage: () => undefined,
    setError: () => undefined,
    setFocusedProjectName: () => undefined,
    setLaterExpanded: () => undefined,
    selectedId: null,
    selectedSessionExists: false,
    view: 'inbox',
    isMobile: false,
    conversationOpen: false,
    runOperation,
  })
  return null
}

function session(
  id: string,
  category: Session['category'],
  todoLaterCount = 0,
): Session {
  return {
    id,
    category,
    isPaused: false,
    kind: null,
    title: id,
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'sample-project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    todoLaterCount,
  }
}

function currentController() {
  if (controller === null) throw new Error('Expected a mounted controller')
  return controller
}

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
  controller = null
  container.remove()
  vi.unstubAllGlobals()
})

it('excludes ended sessions from Close done but still closes them individually', async () => {
  const operations: SessionOperation[] = []
  const runOperation: HarnessProps['runOperation'] = (operation) => {
    operations.push(operation)
    return Promise.resolve(ok(null))
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[
          session('finished-without-later-todos', 'done'),
          { ...session('ended-session', 'done'), isEnded: true },
          session('finished-with-folded-todos', 'done', 2),
          session('still-running', 'in_progress'),
        ]}
        runOperation={runOperation}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'close-done',
      label: 'Close all done',
      description: 'Close every done session',
    })
    await currentController().closeDoneSessions([
      { ...session('ended-session', 'done'), isEnded: true },
    ])
  })

  expect(operations).toEqual([
    {
      type: 'close',
      sessionId: 'finished-without-later-todos',
      keepWorktree: false,
    },
    {
      type: 'close',
      sessionId: 'ended-session',
      keepWorktree: false,
    },
  ])
})

it('leaves Done sessions with living children out of bulk close', async () => {
  const operations: SessionOperation[] = []
  const parent = session('parent-session', 'done')
  const child = {
    ...session('child-session', 'in_progress'),
    ancestorSessionIds: [parent.id],
  }
  const runOperation: HarnessProps['runOperation'] = (operation) => {
    operations.push(operation)
    return Promise.resolve(ok(null))
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[parent, child]}
        runOperation={runOperation}
      />,
    )
  })

  await act(async () => {
    await currentController().closeDoneSessions([parent])
  })

  expect(operations).toEqual([])
})
