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
  onSelectSession,
  onSelectMessage,
  webUis = [],
  onOpenWebUi,
}: Omit<MarkdownSessionLinksValue, 'sessionIds'> & {
  children: ReactNode
  sessions: readonly SessionLinkTarget[]
}) {
  const sessionIdsRef = useRef<{
    ids: readonly string[]
    value: ReadonlySet<string>
  }>({ ids: [], value: new Set() })
  const nextSessionIds = sessions.map(({ id }) => id.toLowerCase()).sort()
  if (
    sessionIdsRef.current.ids.length !== nextSessionIds.length ||
    sessionIdsRef.current.ids.some((id, index) => id !== nextSessionIds[index])
  ) {
    sessionIdsRef.current = {
      ids: nextSessionIds,
      value: new Set(nextSessionIds),
    }
  }
  const sessionIds = sessionIdsRef.current.value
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
