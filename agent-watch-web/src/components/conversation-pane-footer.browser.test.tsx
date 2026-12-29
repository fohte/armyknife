import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationPaneFooter } from '#components/conversation-pane-footer'
import type { ConversationStatusBandState } from '#components/conversation-status-band-state'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import { pendingCardKey } from '#components/pending-cards-model'
import {
  createSessionElapsedStore,
  SessionElapsedStoreProvider,
} from '#components/session-elapsed-context'
import type { BackgroundTask, PendingCard, SessionActions } from '#types'

const session = sessionWaitingForCritReview('sample-session', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
  elapsedSeconds: 72,
})

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const one = [sampleTodo(session, 1)]
const later = [
  sampleTodo(session, 1, { folded: true }),
  sampleTodo(session, 2, { folded: true }),
]

const task: BackgroundTask = {
  id: 'sample-task',
  kind: 'background_task',
  description: 'Watch the sample build',
  elapsedSeconds: 5,
}
const subagent: BackgroundTask = { ...task, kind: 'subagent' }

type Scene = {
  kind?: Exclude<ConversationStatusBandState['kind'], 'compacting'>
  cards?: PendingCard[]
  isMobile?: boolean
  isEnded?: boolean
  startup?: 'pending' | 'stuck'
  backgroundTasks?: BackgroundTask[]
  restartWhenIdle?: boolean
  activeTool?: ComponentProps<typeof ConversationPaneFooter>['activeTool']
  answering?: boolean
}

let container: HTMLDivElement
let root: Root | null = null
const elapsedStore = createSessionElapsedStore()

function render({
  kind = 'working',
  cards = one,
  isMobile = true,
  isEnded = false,
  startup,
  backgroundTasks = [],
  restartWhenIdle = false,
  activeTool,
  answering = false,
}: Scene) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <SessionElapsedStoreProvider store={elapsedStore}>
        <ConversationPaneFooter
          viewProps={{
            session: { ...session, restartWhenIdle },
            messages: [],
            loading: false,
            error: null,
            actions: startup === undefined ? actions : { ...actions, startup },
            onAction: () => Promise.resolve(true),
            onSelectSession: () => undefined,
            isMobile,
            backgroundTasks,
            pendingDescendantCards: cards,
            pendingCardOperationKeys: answering
              ? [pendingCardKey(session.id, 'todo', 1)]
              : [],
          }}
          keyboard={null}
          mergeBandRef={() => undefined}
          lifecycleBand={null}
          subscribeHide={() => () => undefined}
          onPendingCardsOpenChange={() => undefined}
          onSelectSession={() => undefined}
          isEnded={isEnded}
          statusBandState={{ kind, detail: null }}
          activeTool={activeTool}
          onReturnToCard={() => undefined}
          storageAvailable
          composerProps={{
            draft: '',
            actionsSettled: true,
            engine: 'claude',
            skills: [],
            disabled: false,
            isSending: false,
            isProcessingAttachments: false,
            isMobile,
            canInterrupt: false,
            isInterrupting: false,
            attachments: [],
            onDraftChange: () => undefined,
            onKeyDown: () => undefined,
            onPasteFiles: () => undefined,
            onRemoveAttachment: () => undefined,
            onSend: () => undefined,
            onInterrupt: () => undefined,
            restoreSignal: 0,
          }}
          focusDraft={null}
          displayedError={null}
        />
      </SessionElapsedStoreProvider>,
    )
  })
}

function bandTitleAndLineParts() {
  const line = document.querySelector('.pending-cards-line')
  return {
    band:
      document.querySelector('.conversation-status-band-label')?.textContent ??
      null,
    line:
      line === null
        ? null
        : Array.from(line.children, (part) => part.textContent).join('|'),
  }
}

const phoneLine = '|To-do|Sample to-do 1|▴'
const mergedLine = '|To-do|Sample to-do 1|Working1m 12s|▴'
const desktopLine = '|To-do|Sample to-do 1|Show ▴'
const working = 'Working · 1m 12s'

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
  elapsedStore.remove(session.id)
  window.localStorage.clear()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it.each<{
  name: string
  scene: Scene
  band: string | null
  line: string | null
}>([
  { name: 'a running turn', scene: {}, band: null, line: mergedLine },
  {
    name: 'a running command',
    scene: { activeTool: { tool: 'Bash', target: 'npm test -- retry' } },
    band: null,
    line: mergedLine,
  },
  {
    name: 'a pending restart',
    scene: { restartWhenIdle: true },
    band: null,
    line: mergedLine,
  },
  {
    name: 'only later items',
    scene: { cards: later },
    band: null,
    line: '|2 for later|To-do ·|Sample to-do 1|Working1m 12s|▴',
  },
  {
    name: 'a background task',
    scene: { backgroundTasks: [task] },
    band: working,
    line: phoneLine,
  },
  {
    name: 'a subagent',
    scene: { backgroundTasks: [subagent] },
    band: working,
    line: phoneLine,
  },
  {
    name: 'a session stopped on a proposal',
    scene: { kind: 'proposal' },
    band: null,
    line: phoneLine,
  },
  {
    name: 'a session stopped on a to-do with work still running',
    scene: { kind: 'todo', backgroundTasks: [task, subagent] },
    band: null,
    line: phoneLine,
  },
  {
    name: 'another band',
    scene: { kind: 'stopped' },
    band: 'Stopped',
    line: phoneLine,
  },
  {
    name: 'a running turn with nothing waiting',
    scene: { cards: [] },
    band: working,
    line: null,
  },
  {
    name: 'a proposal band with nothing waiting',
    scene: { kind: 'proposal', cards: [] },
    band: 'Proposal',
    line: null,
  },
  {
    name: 'the only item being answered',
    scene: { answering: true },
    band: working,
    line: null,
  },
  {
    name: 'an ended session',
    scene: { isEnded: true },
    band: null,
    line: phoneLine,
  },
  {
    name: 'a session starting up',
    scene: { startup: 'pending' },
    band: null,
    line: phoneLine,
  },
  {
    name: 'a running turn on a desktop',
    scene: { isMobile: false },
    band: working,
    line: desktopLine,
  },
  {
    name: 'a proposal band on a desktop',
    scene: { isMobile: false, kind: 'proposal' },
    band: 'Proposal',
    line: desktopLine,
  },
  {
    name: 'a to-do band on a desktop',
    scene: { isMobile: false, kind: 'todo' },
    band: 'To-do',
    line: desktopLine,
  },
])('draws the band and the line for $name', ({ scene, band, line }) => {
  render(scene)

  expect(bandTitleAndLineParts()).toEqual({ band, line })
})

it('advances the running time on the line each second', async () => {
  vi.useFakeTimers()
  elapsedStore.setStartedAt(session.id, Date.now())
  render({})
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  expect(bandTitleAndLineParts()).toEqual({
    band: null,
    line: '|To-do|Sample to-do 1|Working1m 13s|▴',
  })
})

function waitingLine() {
  const line = document.querySelector<HTMLButtonElement>('.pending-cards-line')
  if (line === null) throw new Error('Missing the waiting line')
  return line
}

it('names the phone line button with the running time', async () => {
  render({})

  await expect
    .element(waitingLine())
    .toHaveAccessibleName('To-do Sample to-do 1 Working 1m 12s')
})

it('tells that the phone line is open by its mark and state', async () => {
  render({})
  const line = waitingLine()
  await act(async () => {
    await userEvent.click(line)
  })

  const openState = () => ({
    expanded: line.getAttribute('aria-expanded'),
    ...bandTitleAndLineParts(),
  })
  expect(openState()).toEqual({
    expanded: 'true',
    band: null,
    line: '|1 waiting for you|Working1m 12s|▾',
  })
})
