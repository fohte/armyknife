import type { SessionEngine } from '#new-session-api'

export type RestartAllMode = 'immediate' | 'whenIdle'
export type RestartAllEngine = 'all' | SessionEngine

type RestartAllSessionReason = {
  sessionId: string
  reason: string
}

export type RestartAllPreview = {
  targets: { sessionId: string; engine: SessionEngine }[]
  // Paused Claude Code sessions whose process has exited; they can only take a
  // model update.
  stopped: { sessionId: string }[]
  excluded: RestartAllSessionReason[]
  unknown: RestartAllSessionReason[]
}

type RestartAllResult = {
  sessionId: string
  outcome: 'restarted' | 'scheduled' | 'excluded' | 'failed' | 'updatesOnResume'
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
      updateToLatestModel?: boolean
    }
  | { kind: 'error'; message: string }
