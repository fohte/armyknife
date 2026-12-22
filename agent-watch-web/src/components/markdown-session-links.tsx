import {
  createContext,
  type ReactNode,
  useContext,
  useMemo,
  useRef,
} from 'react'

import { reuseEqualValue } from '#components/conversation-message-sharing'
import type { SessionLinkTarget } from '#types'

type MarkdownSessionLinksValue = {
  // Selects the phone form of a reference link.
  isMobile?: boolean | undefined
  sessionIds: ReadonlySet<string>
  onSelectSession?: (id: string) => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  webUis?: readonly WebUiLinkTarget[]
  onOpenWebUi?: (webUi: WebUiLinkTarget, url: string) => void
}

export type WebUiLinkTarget = {
  name: string
  url: string
  exposedUrl?: string | null
}

const MarkdownSessionLinksContext = createContext<MarkdownSessionLinksValue>({
  sessionIds: new Set(),
})

const CurrentSessionLinkTargetsContext = createContext<
  ReadonlyMap<string, SessionLinkTarget>
>(new Map())

export function MarkdownSessionLinksProvider({
  children,
  sessions,
  isMobile = false,
  onSelectSession,
  onSelectMessage,
  webUis = [],
  onOpenWebUi,
}: Omit<MarkdownSessionLinksValue, 'sessionIds'> & {
  children: ReactNode
  sessions: readonly SessionLinkTarget[]
}) {
  const sessionIdsRef = useRef<ReadonlySet<string>>(new Set())
  const sessionsRef = useRef<readonly SessionLinkTarget[] | null>(null)
  if (sessionsRef.current !== sessions) {
    if (
      sessionIdsRef.current.size !== sessions.length ||
      sessions.some(({ id }) => !sessionIdsRef.current.has(id.toLowerCase()))
    ) {
      sessionIdsRef.current = new Set(
        sessions.map(({ id }) => id.toLowerCase()),
      )
    }
    sessionsRef.current = sessions
  }
  const sessionIds = sessionIdsRef.current
  const currentTargets = useMemo(
    () =>
      new Map(sessions.map((session) => [session.id.toLowerCase(), session])),
    [sessions],
  )
  const callbacksRef = useRef({
    onOpenWebUi,
    onSelectMessage,
    onSelectSession,
  })
  callbacksRef.current = { onOpenWebUi, onSelectMessage, onSelectSession }
  const stableCallbacks = useMemo(
    () => ({
      onOpenWebUi: (webUi: WebUiLinkTarget, url: string) =>
        callbacksRef.current.onOpenWebUi?.(webUi, url),
      onSelectMessage: (sessionId: string, messageId: string) =>
        callbacksRef.current.onSelectMessage?.(sessionId, messageId),
      onSelectSession: (id: string) =>
        callbacksRef.current.onSelectSession?.(id),
    }),
    [],
  )
  const webUisRef = useRef<readonly WebUiLinkTarget[] | null>(null)
  const stableWebUis = reuseEqualValue(webUisRef.current, webUis)
  webUisRef.current = stableWebUis
  const value = useMemo(
    () => ({
      sessionIds,
      isMobile,
      webUis: stableWebUis,
      ...(onSelectSession === undefined
        ? {}
        : { onSelectSession: stableCallbacks.onSelectSession }),
      ...(onSelectMessage === undefined
        ? {}
        : { onSelectMessage: stableCallbacks.onSelectMessage }),
      ...(onOpenWebUi === undefined
        ? {}
        : { onOpenWebUi: stableCallbacks.onOpenWebUi }),
    }),
    [
      onOpenWebUi !== undefined,
      onSelectMessage !== undefined,
      isMobile,
      onSelectSession !== undefined,
      sessionIds,
      stableCallbacks,
      stableWebUis,
    ],
  )

  return (
    <CurrentSessionLinkTargetsContext.Provider value={currentTargets}>
      <MarkdownSessionLinksContext.Provider value={value}>
        {children}
      </MarkdownSessionLinksContext.Provider>
    </CurrentSessionLinkTargetsContext.Provider>
  )
}

export function useMarkdownSessionLinks() {
  return useContext(MarkdownSessionLinksContext)
}

export function useCurrentSessionLinkTarget(id: string) {
  return useContext(CurrentSessionLinkTargetsContext).get(id.toLowerCase())
}
