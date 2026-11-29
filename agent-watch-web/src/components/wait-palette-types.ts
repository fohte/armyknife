import type { SessionRowData } from '#components/session-row'

export type WaitCandidateKind = 'task' | 'pull-request' | 'issue' | 'session'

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
  waitsForTask?: string
  sessionDetails?: SessionRowData
}

export type WaitPaletteError = {
  type: 'load' | 'submission'
  message: string
}
