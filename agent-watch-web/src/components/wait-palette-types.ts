import type { SessionRowData } from '#components/session-row'
import type { SearchHit } from '#palette-search'
import type { OpenTqTask } from '#session-task-api'
import type { PullRequestCondition } from '#types'

type WaitCandidateKind = 'task' | 'pull-request' | 'issue' | 'session'

export type WaitCandidate = {
  id: string
  kind: WaitCandidateKind
  reference?: string
  title: string
  number?: number
  priority?: number
  parentTaskNumber?: number
  repository?: string
  ciState?: string
  detail?: string
  status?: string
  disabled?: boolean
  condition?: PullRequestCondition
  // A matching session stands for this task where sessions are listed too.
  listedAsSession?: boolean
  sessionDetails?: SessionRowData
  // Set on a search result: what the search matched in it.
  hits?: readonly SearchHit[]
}

export type WaitPaletteError = {
  type: 'load' | 'submission'
  message: string
}

// The request running to give the session a tq task.
export type WaitPalettePendingTask =
  { type: 'create' } | { type: 'link'; taskNumber: number }

export type WaitPaletteTaskList = { query: string } & (
  | { status: 'loading' }
  | { status: 'failed' }
  | { status: 'ready'; tasks: readonly OpenTqTask[] }
)

export type WaitPaletteTaskSetup = {
  // Empty when the session has no repository.
  repo: string
  pending: WaitPalettePendingTask | null
  failure: {
    from: 'create' | 'link'
    title: string
    reason: string
  } | null
  // A created task that is not linked to the session yet.
  unlinkedTaskNumber: number | null
  taskList: WaitPaletteTaskList | null
  onCreate: () => void
  onOpenList: () => void
  onCloseList: () => void
  onListQueryChange: (query: string) => void
  onRetryList: () => void
  onLink: (task: OpenTqTask) => void
}

const noop = () => undefined

export const NO_TASK_SETUP: WaitPaletteTaskSetup = {
  repo: '',
  pending: null,
  failure: null,
  unlinkedTaskNumber: null,
  taskList: null,
  onCreate: noop,
  onOpenList: noop,
  onCloseList: noop,
  onListQueryChange: noop,
  onRetryList: noop,
  onLink: noop,
}
