import { useCallback, useState } from 'react'

import { ConversationLifecycleBand } from '#components/conversation-lifecycle-band'
import { PaneSnapshot } from '#components/pane-snapshot'
import type { PermissionRequestIdentity } from '#components/permission-card'
import { usePaneSnapshot } from '#components/use-pane-snapshot'
import { useSessionResume } from '#components/use-session-resume'
import type { Session, SessionActions } from '#types'

type ConversationAction = (
  action: string,
  payload?: Record<string, unknown>,
  permissionIdentity?: PermissionRequestIdentity,
) => Promise<boolean>

type UseConversationLifecycleBandOptions = {
  sessionId: string
  repo: string
  sessionRefreshKey: number
  startup: SessionActions['startup']
  startupAt: SessionActions['startupAt']
  isEnded: boolean
  restartWhenIdle?: boolean
  isResuming: boolean
  endedAt: string | undefined
  canResume: boolean
  resumeDisabledReason: SessionActions['resumeDisabledReason']
  canOpenInTerminal: boolean
  isMobile: boolean
  retryPending: boolean
  onAction: ConversationAction
  onOpenInTerminal?: (() => void) | undefined
  onRetryStuckResume: () => Promise<boolean>
  onClose?: (() => void) | undefined
}

export function useConversationLifecycleBand({
  sessionId,
  repo,
  sessionRefreshKey,
  startup,
  startupAt,
  isEnded,
  restartWhenIdle = false,
  isResuming,
  endedAt,
  canResume,
  resumeDisabledReason,
  canOpenInTerminal,
  isMobile,
  retryPending,
  onAction,
  onOpenInTerminal,
  onRetryStuckResume,
  onClose,
}: UseConversationLifecycleBandOptions) {
  const [startupCause, setStartupCause] = useState<'resumed' | 'sent'>(
    'resumed',
  )
  const onLifecycleAction = useCallback(
    (...args: Parameters<ConversationAction>) => {
      const [action] = args
      if (action === 'messages') setStartupCause('sent')
      if (action === 'resume') setStartupCause('resumed')
      return onAction(...args)
    },
    [onAction],
  )
  const { isPending: isResumePending, resume } = useSessionResume(
    sessionId,
    isEnded,
    isResuming,
    onLifecycleAction,
  )
  const resumeFromLifecycleBand = useCallback(() => {
    void resume()
  }, [resume])
  const openInTerminal = useCallback(() => {
    if (onOpenInTerminal === undefined) {
      void onAction('focus')
    } else {
      onOpenInTerminal()
    }
  }, [onAction, onOpenInTerminal])
  const [paneVisible, setPaneVisible] = useState(false)
  const [paneRefreshKey, setPaneRefreshKey] = useState(0)
  const paneSnapshot = usePaneSnapshot({
    sessionId,
    enabled: paneVisible && startup === 'stuck',
    refreshKey: `${String(sessionRefreshKey)}:${String(paneRefreshKey)}`,
  })
  const togglePane = useCallback(() => {
    setPaneVisible((visible) => !visible)
  }, [])
  const retryStuckResume = useCallback(async () => {
    const succeeded = await onRetryStuckResume()
    if (succeeded) {
      setStartupCause('resumed')
      setPaneRefreshKey((current) => current + 1)
    }
    return succeeded
  }, [onRetryStuckResume])
  const pane = (
    <PaneSnapshot
      repo={repo}
      snapshot={paneSnapshot.snapshot}
      loading={paneSnapshot.loading}
      error={paneSnapshot.error}
      isMobile={isMobile}
      onRefresh={() => void paneSnapshot.refresh()}
    />
  )
  const lifecycleBand =
    restartWhenIdle || isEnded || startup !== undefined ? (
      <ConversationLifecycleBand
        endedAt={endedAt}
        startup={startup}
        startupAt={startupAt}
        startKind={startupCause}
        isEnded={isEnded}
        restartWhenIdle={restartWhenIdle}
        isResuming={isResumePending}
        canResume={canResume}
        resumeDisabledReason={resumeDisabledReason}
        isMobile={isMobile}
        canOpenInTerminal={canOpenInTerminal}
        paneVisible={paneVisible}
        pane={pane}
        onResume={resumeFromLifecycleBand}
        onCancelRestart={() => {
          void onLifecycleAction('restart/cancel')
        }}
        onTogglePane={togglePane}
        onOpenInTerminal={openInTerminal}
        onRetry={() => {
          void retryStuckResume()
        }}
        retryPending={retryPending}
        onClose={onClose ?? (() => undefined)}
      />
    ) : null

  return {
    lifecycleBand,
    onLifecycleAction,
    openInTerminal,
    resume,
    isResumePending,
  }
}

// What the band reads from the session and from what it currently allows.
export function sessionLifecycleOptions(
  session: Session,
  actions: SessionActions | null,
) {
  return {
    sessionId: session.id,
    repo: session.repo,
    startup: actions?.startup,
    startupAt: actions?.startupAt,
    isEnded: actions?.message === false,
    restartWhenIdle: session.restartWhenIdle === true,
    endedAt: session.updatedAt,
    canResume: actions?.resume !== false,
    resumeDisabledReason: actions?.resumeDisabledReason,
    canOpenInTerminal: actions?.openInTerminal ?? false,
  }
}
