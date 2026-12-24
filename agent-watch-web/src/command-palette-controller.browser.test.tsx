import { errAsync, ok, ResultAsync } from 'neverthrow'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type {
  AsyncActionOutcome,
  StartAsyncActionOptions,
} from '#async-action-feedback'
import { useCommandPaletteController } from '#command-palette-controller'
import type {
  RestartAllDialogState,
  RestartAllPreview,
} from '#restart-all-types'
import type { SessionOperation } from '#session-operation-types'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null
let controller: ReturnType<typeof useCommandPaletteController> | null = null

type ControllerOptions = Parameters<typeof useCommandPaletteController>[0]

type HarnessProps = {
  sessions: readonly Session[]
  runOperation: ControllerOptions['runOperation']
  restartAllApi?: ControllerOptions['restartAllApi']
  startAsyncAction?: ControllerOptions['startAsyncAction']
}

function ControllerHarness({
  sessions,
  runOperation,
  restartAllApi,
  startAsyncAction,
}: HarnessProps) {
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
    startAsyncAction: startAsyncAction ?? (() => -1),
    ...(restartAllApi === undefined ? {} : { restartAllApi }),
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

it('checks restart targets before posting the selected live sessions', async () => {
  const preview = {
    targets: [
      { sessionId: 'live-a', engine: 'claude' as const },
      { sessionId: 'live-b', engine: 'claude' as const },
    ],
    stopped: [{ sessionId: 'paused' }],
    excluded: [{ sessionId: 'stopped', reason: 'The process has exited.' }],
    unknown: [
      { sessionId: 'uncertain', reason: 'No terminal pane is recorded.' },
    ],
  }
  const response = {
    results: [
      { sessionId: 'live-a', outcome: 'restarted' as const },
      { sessionId: 'live-b', outcome: 'failed' as const, reason: 'Pane busy.' },
    ],
  }
  const calls: unknown[] = []
  const startedActions: StartAsyncActionOptions[] = []
  const actionRuns: Promise<AsyncActionOutcome>[] = []
  let finishRestart: (value: typeof response) => void = () => undefined
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: () => ResultAsync.fromSafePromise(Promise.resolve(preview)),
    restartSessions: (mode, sessionIds) => {
      calls.push({ path: '/api/restart-all', body: { mode, sessionIds } })
      return ResultAsync.fromSafePromise(
        new Promise<typeof response>((resolve) => {
          finishRestart = resolve
        }),
      )
    },
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({ cancelled: [], failed: [] }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
        startAsyncAction={(options) => {
          startedActions.push(options)
          actionRuns.push(options.run(() => undefined))
          return 0
        }}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'restart-all-now',
      label: 'Restart all sessions now',
      description: 'Restart every live session immediately',
    })
  })
  expect(currentController().restartAllDialogState).toEqual({
    kind: 'confirm',
    mode: 'immediate',
    engine: 'all',
    preview,
    updateToLatestModel: false,
  } satisfies RestartAllDialogState)

  act(() => {
    currentController().confirmRestartAll()
    currentController().confirmRestartAll()
  })

  expect(currentController().restartAllDialogState).toBeNull()
  expect(
    startedActions.map(({ kind, sessionId, sessionTitle }) => ({
      kind,
      sessionId,
      sessionTitle,
    })),
  ).toEqual([
    {
      kind: 'restart_all',
      sessionId: 'all-sessions',
      sessionTitle: 'All sessions',
    },
  ])

  const action = startedActions[0]
  if (action === undefined)
    throw new Error('Expected a started Activity action')
  let outcome: Awaited<ReturnType<typeof action.run>> | undefined
  await act(async () => {
    const actionRun = actionRuns[0]
    if (actionRun === undefined) throw new Error('Expected the action to run')
    finishRestart(response)
    outcome = await actionRun
  })
  expect(calls).toEqual([
    {
      path: '/api/restart-all',
      body: { mode: 'immediate', sessionIds: ['live-a', 'live-b'] },
    },
  ])
  expect(outcome).toEqual({
    status: 'restartAllPartial',
    title: 'Restarted 1 of 2 sessions',
    notes: [
      { tone: 'error', text: 'live-b: Pane busy.' },
      { tone: 'muted', text: '1 excluded · 1 unknown' },
    ],
    retryable: false,
  })
})

it('updates stopped sessions only while the choice is on for this dialog', async () => {
  const preview = {
    targets: [],
    stopped: [{ sessionId: 'paused' }],
    excluded: [],
    unknown: [],
  }
  const restartRequests: unknown[] = []
  const startedActions: StartAsyncActionOptions[] = []
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: () => ResultAsync.fromSafePromise(Promise.resolve(preview)),
    restartSessions: (mode, sessionIds, stoppedSessionIds) => {
      restartRequests.push({ mode, sessionIds, stoppedSessionIds })
      return ResultAsync.fromSafePromise(
        Promise.resolve({
          results: [
            { sessionId: 'paused', outcome: 'updatesOnResume' as const },
          ],
        }),
      )
    },
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({ cancelled: [], failed: [] }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
        startAsyncAction={(options) => {
          startedActions.push(options)
          return 0
        }}
      />,
    )
  })
  const open = () =>
    act(async () => {
      await currentController().runCommand({
        type: 'command',
        id: 'restart-all-now',
        label: 'Restart all sessions now',
        description: 'Restart every live session immediately',
      })
    })

  await open()
  act(() => {
    currentController().changeRestartAllUpdateToLatestModel(true)
  })
  act(() => {
    currentController().cancelRestartAllDialog()
  })
  await open()
  // Nothing is running, so the unchecked choice leaves nothing to do.
  act(() => {
    currentController().confirmRestartAll()
  })
  await act(async () => {
    await currentController().changeRestartAllEngine('claude')
  })
  act(() => {
    currentController().changeRestartAllUpdateToLatestModel(true)
  })
  await act(async () => {
    await currentController().changeRestartAllEngine('codex')
  })
  // Codex takes no update.
  act(() => {
    currentController().confirmRestartAll()
  })
  await act(async () => {
    await currentController().changeRestartAllEngine('all')
  })
  act(() => {
    currentController().confirmRestartAll()
  })
  await act(async () => {
    await startedActions[0]?.run(() => undefined)
  })

  const snapshot = () => ({
    runningTitles: startedActions.map(({ runningTitle }) => runningTitle),
    restartRequests,
  })
  expect(snapshot()).toEqual({
    runningTitles: ['Updating stopped sessions'],
    restartRequests: [
      { mode: 'immediate', sessionIds: [], stoppedSessionIds: ['paused'] },
    ],
  })
})

it('refreshes the selected engine preview and posts only its targets', async () => {
  const allPreview = {
    targets: [
      { sessionId: 'live-claude', engine: 'claude' as const },
      { sessionId: 'live-codex', engine: 'codex' as const },
    ],
    stopped: [],
    excluded: [],
    unknown: [],
  }
  const claudePreview = {
    targets: [{ sessionId: 'live-claude', engine: 'claude' as const }],
    stopped: [],
    excluded: [],
    unknown: [],
  }
  const previewRequests: (string | undefined)[] = []
  const restartRequests: unknown[] = []
  const startedActions: StartAsyncActionOptions[] = []
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: (engine) => {
      previewRequests.push(engine)
      return ResultAsync.fromSafePromise(
        Promise.resolve(engine === 'claude' ? claudePreview : allPreview),
      )
    },
    restartSessions: (mode, sessionIds) => {
      restartRequests.push({ mode, sessionIds })
      return ResultAsync.fromSafePromise(Promise.resolve({ results: [] }))
    },
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({ cancelled: [], failed: [] }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
        startAsyncAction={(options) => {
          startedActions.push(options)
          return 0
        }}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'restart-all-when-idle',
      label: 'Restart all sessions when idle',
      description: 'Restart every live session after it becomes idle',
    })
  })
  await act(async () => {
    await currentController().changeRestartAllEngine('claude')
  })
  expect(currentController().restartAllDialogState).toEqual({
    kind: 'confirm',
    mode: 'whenIdle',
    engine: 'claude',
    preview: claudePreview,
    updateToLatestModel: false,
  })

  act(() => {
    currentController().confirmRestartAll()
  })
  const action = startedActions[0]
  if (action === undefined)
    throw new Error('Expected a started Activity action')
  await act(async () => {
    await action.run(() => undefined)
  })

  expect(previewRequests).toEqual([undefined, 'claude'])
  expect(action.runningTitle).toEqual('Scheduling restarts')
  expect(restartRequests).toEqual([
    { mode: 'whenIdle', sessionIds: ['live-claude'] },
  ])
})

it('keeps a latest-model choice made while the engine preview loads', async () => {
  const preview = { targets: [], stopped: [], excluded: [], unknown: [] }
  let finishPreview: (value: RestartAllPreview) => void = () => undefined
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: (engine) =>
      ResultAsync.fromSafePromise(
        engine === undefined
          ? Promise.resolve(preview)
          : new Promise<RestartAllPreview>((resolve) => {
              finishPreview = resolve
            }),
      ),
    restartSessions: () =>
      ResultAsync.fromSafePromise(Promise.resolve({ results: [] })),
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({ cancelled: [], failed: [] }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'restart-all-now',
      label: 'Restart all sessions now',
      description: 'Restart every live session immediately',
    })
  })
  let engineChange: Promise<void> | undefined
  act(() => {
    engineChange = currentController().changeRestartAllEngine('claude')
  })
  act(() => {
    currentController().changeRestartAllUpdateToLatestModel(true)
  })
  await act(async () => {
    finishPreview(preview)
    await engineChange
  })

  expect(currentController().restartAllDialogState).toEqual({
    kind: 'confirm',
    mode: 'immediate',
    engine: 'claude',
    preview,
    updateToLatestModel: true,
  })
})

it('discards an engine preview response after the dialog is canceled', async () => {
  const preview = {
    targets: [{ sessionId: 'live-session', engine: 'claude' as const }],
    stopped: [],
    excluded: [],
    unknown: [],
  }
  let resolveFilteredPreview: (value: RestartAllPreview) => void = () =>
    undefined
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: (engine) =>
      ResultAsync.fromSafePromise(
        engine === 'claude'
          ? new Promise<RestartAllPreview>((resolve) => {
              resolveFilteredPreview = resolve
            })
          : Promise.resolve(preview),
      ),
    restartSessions: () =>
      ResultAsync.fromSafePromise(Promise.resolve({ results: [] })),
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({ cancelled: [], failed: [] }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'restart-all-now',
      label: 'Restart all sessions now',
      description: 'Restart every live session immediately',
    })
  })
  let pendingPreview: Promise<void> | undefined
  await act(async () => {
    pendingPreview = currentController().changeRestartAllEngine('claude')
    await Promise.resolve()
  })
  act(() => {
    currentController().cancelRestartAllDialog()
  })
  if (pendingPreview === undefined)
    throw new Error('Expected a preview request')
  await act(async () => {
    resolveFilteredPreview(preview)
    await pendingPreview
  })

  expect(currentController().restartAllDialogState).toBeNull()
})

it('shows an error when an engine preview refresh fails', async () => {
  const preview = {
    targets: [{ sessionId: 'live-session', engine: 'claude' as const }],
    stopped: [],
    excluded: [],
    unknown: [],
  }
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: (engine) =>
      engine === 'claude'
        ? errAsync(new Error('Could not load Claude sessions.'))
        : ResultAsync.fromSafePromise(Promise.resolve(preview)),
    restartSessions: () =>
      ResultAsync.fromSafePromise(Promise.resolve({ results: [] })),
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({ cancelled: [], failed: [] }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'restart-all-now',
      label: 'Restart all sessions now',
      description: 'Restart every live session immediately',
    })
  })
  await act(async () => {
    await currentController().changeRestartAllEngine('claude')
  })

  expect(currentController().restartAllDialogState).toEqual({
    kind: 'error',
    message: 'Could not load Claude sessions.',
  })
})

it('starts cancellation of scheduled restarts as an Activity action', async () => {
  const startedActions: StartAsyncActionOptions[] = []
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({
          targets: [],
          stopped: [],
          excluded: [],
          unknown: [],
        }),
      ),
    restartSessions: () =>
      ResultAsync.fromSafePromise(Promise.resolve({ results: [] })),
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({
          cancelled: ['session-a'],
          failed: [
            { sessionId: 'session-b', reason: 'Session is unavailable.' },
          ],
        }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
        startAsyncAction={(options) => {
          startedActions.push(options)
          return 0
        }}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'cancel-all-restarts',
      label: 'Cancel all scheduled restarts',
      description: 'Cancel every restart scheduled for when idle',
    })
  })

  expect(currentController().restartAllDialogState).toBeNull()
  expect(startedActions.map(({ kind }) => kind)).toEqual([
    'cancel_all_restarts',
  ])
  const action = startedActions[0]
  if (action === undefined)
    throw new Error('Expected a started Activity action')
  await expect(action.run(() => undefined)).resolves.toEqual({
    status: 'cancelAllRestartsPartial',
    message: 'Canceled 1 scheduled restart · Failed 1',
    error: 'session-b: Session is unavailable.',
    retryable: false,
  })
})

it('records request errors for restart and cancellation in Activity', async () => {
  const startedActions: StartAsyncActionOptions[] = []
  const actionRuns: Promise<AsyncActionOutcome>[] = []
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({
          targets: [{ sessionId: 'session-a', engine: 'claude' as const }],
          stopped: [],
          excluded: [],
          unknown: [],
        }),
      ),
    restartSessions: () => errAsync(new Error('')),
    cancelAll: () => errAsync(new Error('')),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
        startAsyncAction={(options) => {
          startedActions.push(options)
          actionRuns.push(options.run(() => undefined))
          return 0
        }}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'restart-all-now',
      label: 'Restart all sessions now',
      description: 'Restart every live session immediately',
    })
  })
  act(() => {
    currentController().confirmRestartAll()
  })
  const restartRun = actionRuns[0]
  if (restartRun === undefined) throw new Error('Expected a restart action')
  let restartOutcome: AsyncActionOutcome | undefined
  await act(async () => {
    restartOutcome = await restartRun
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'cancel-all-restarts',
      label: 'Cancel all scheduled restarts',
      description: 'Cancel every restart scheduled for when idle',
    })
  })
  const cancelRun = actionRuns[1]
  if (cancelRun === undefined) throw new Error('Expected a cancellation action')
  let cancelOutcome: AsyncActionOutcome | undefined
  await act(async () => {
    cancelOutcome = await cancelRun
  })

  const snapshot = () => ({
    kinds: startedActions.map(({ kind }) => kind),
    outcomes: [restartOutcome, cancelOutcome],
    dialogState: currentController().restartAllDialogState,
  })
  expect(snapshot()).toEqual({
    kinds: ['restart_all', 'cancel_all_restarts'],
    outcomes: [
      {
        status: 'restartAllFailed',
        error: 'Could not restart the sessions.',
      },
      {
        status: 'cancelAllRestartsFailed',
        error: 'Could not cancel scheduled restarts.',
      },
    ],
    dialogState: null,
  })
})

it('does not submit a bulk restart when the preview has no eligible targets', async () => {
  const restartSessions = vi.fn(() =>
    ResultAsync.fromSafePromise(Promise.resolve({ results: [] })),
  )
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({
          targets: [],
          stopped: [],
          excluded: [
            { sessionId: 'stopped-session', reason: 'Process exited.' },
          ],
          unknown: [],
        }),
      ),
    restartSessions,
    cancelAll: () =>
      ResultAsync.fromSafePromise(
        Promise.resolve({ cancelled: [], failed: [] }),
      ),
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
      />,
    )
  })

  await act(async () => {
    await currentController().runCommand({
      type: 'command',
      id: 'restart-all-when-idle',
      label: 'Restart all sessions when idle',
      description: 'Restart every live session after it becomes idle',
    })
  })
  act(() => {
    currentController().confirmRestartAll()
  })

  expect(currentController().restartAllDialogState).toEqual({
    kind: 'confirm',
    mode: 'whenIdle',
    engine: 'all',
    preview: {
      targets: [],
      stopped: [],
      excluded: [{ sessionId: 'stopped-session', reason: 'Process exited.' }],
      unknown: [],
    },
    updateToLatestModel: false,
  })
  expect(restartSessions.mock.calls).toEqual([])
})

it('ignores another bulk command while the preview request is pending', async () => {
  const preview = {
    targets: [{ sessionId: 'live-session', engine: 'claude' as const }],
    stopped: [],
    excluded: [],
    unknown: [],
  }
  let resolvePreview: (value: RestartAllPreview) => void = () => undefined
  const cancelAll = vi.fn(() =>
    ResultAsync.fromSafePromise(Promise.resolve({ cancelled: [], failed: [] })),
  )
  const restartAllApi: NonNullable<ControllerOptions['restartAllApi']> = {
    getPreview: () =>
      ResultAsync.fromSafePromise(
        new Promise((resolve) => {
          resolvePreview = resolve
        }),
      ),
    restartSessions: () =>
      ResultAsync.fromSafePromise(Promise.resolve({ results: [] })),
    cancelAll,
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ControllerHarness
        sessions={[]}
        runOperation={() => Promise.resolve(ok(null))}
        restartAllApi={restartAllApi}
      />,
    )
  })

  let pendingPreview = Promise.resolve()
  await act(async () => {
    pendingPreview = currentController().runCommand({
      type: 'command',
      id: 'restart-all-now',
      label: 'Restart all sessions now',
      description: 'Restart every live session immediately',
    })
    await currentController().runCommand({
      type: 'command',
      id: 'cancel-all-restarts',
      label: 'Cancel all scheduled restarts',
      description: 'Cancel every restart scheduled for when idle',
    })
  })

  expect(cancelAll.mock.calls).toEqual([])
  await act(async () => {
    resolvePreview(preview)
    await pendingPreview
  })

  expect(currentController().restartAllDialogState).toEqual({
    kind: 'confirm',
    mode: 'immediate',
    engine: 'all',
    preview,
    updateToLatestModel: false,
  })
})
