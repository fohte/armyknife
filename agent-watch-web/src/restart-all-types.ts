import type { SessionEngine } from '#new-session-api'

export type RestartAllMode = 'immediate' | 'whenIdle'
export type RestartAllEngine = 'all' | SessionEngine

type RestartAllSessionReason = {
  sessionId: string
  reason: string
}

export type RestartAllPreview = {
  targets: { sessionId: string }[]
  excluded: RestartAllSessionReason[]
  unknown: RestartAllSessionReason[]
}

type RestartAllResult = {
  sessionId: string
  outcome: 'restarted' | 'scheduled' | 'excluded' | 'failed'
  reason?: string
}

export type RestartAllResponse = { results: RestartAllResult[] }

export type CancelRestartAllResponse = {
  cancelled: string[]
  failed: RestartAllSessionReason[]
}

export type RestartAllDialogState =
  | { kind: 'loading-preview'; mode: RestartAllMode }
  | {
      kind: 'confirm'
      mode: RestartAllMode
      engine: RestartAllEngine
      preview: RestartAllPreview
      previewLoading?: boolean
    }
  | {
      kind: 'submitting'
      mode: RestartAllMode
      engine: RestartAllEngine
      preview: RestartAllPreview
    }
  | {
      kind: 'restart-result'
      mode: RestartAllMode
      preview: RestartAllPreview
      response: RestartAllResponse
    }
  | { kind: 'canceling' }
  | { kind: 'cancel-result'; response: CancelRestartAllResponse }
  | { kind: 'error'; message: string }
