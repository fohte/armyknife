import {
  createContext,
  type ReactNode,
  useContext,
  useMemo,
  useRef,
} from 'react'

import { reuseEqualValue } from '#components/conversation-message-sharing'
import {
  findGithubReferences,
  findTaskNumbers,
} from '#components/markdown-references'
import { useReferenceKeys } from '#reference-store'
import { ReferencedItemsContext } from '#referenced-items'
import { ReferencedSessionsContext } from '#referenced-sessions'
import type { SessionLinkTarget } from '#types'

type MarkdownSessionLinksValue = {
  isMobile?: boolean | undefined
  sessionIds: ReadonlySet<string>
  // The tasks and GitHub items that become links where session IDs do.
  taskNumbers?: ReadonlySet<string>
  githubReferences?: ReadonlySet<string>
  // Looks up the tasks and GitHub items that a message mentions.
  requestItems?: (markdown: string) => void
  onSelectSession?: (id: string) => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  webUis?: readonly WebUiLinkTarget[]
  onOpenWebUi?: (webUi: WebUiLinkTarget, url: string) => void
  // Looks up the IDs in a message that the list does not show.
  requestReferences?: (ids: readonly string[]) => void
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
}: Omit<
  MarkdownSessionLinksValue,
  | 'sessionIds'
  | 'taskNumbers'
  | 'githubReferences'
  | 'requestItems'
  | 'requestReferences'
> & {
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
  const listedIds = sessionIdsRef.current
  const references = useContext(ReferencedSessionsContext)
  const referencedIds = useReferenceKeys(references?.store)
  const sessionIds = useMemo(
    () =>
      referencedIds.size === 0
        ? listedIds
        : new Set([...listedIds, ...referencedIds]),
    [listedIds, referencedIds],
  )
  const requestReferences = useMemo(
    () =>
      references === null
        ? undefined
        : (ids: readonly string[]) => {
            references.store.request(ids.filter((id) => !listedIds.has(id)))
          },
    [listedIds, references],
  )
  const items = useContext(ReferencedItemsContext)
  const taskNumbers = useReferenceKeys(items?.tasks)
  const githubReferences = useReferenceKeys(items?.github)
  const requestItems = useMemo(
    () =>
      items === null
        ? undefined
        : (markdown: string) => {
            items.tasks.request(findTaskNumbers(markdown))
            items.github.request(findGithubReferences(markdown))
          },
    [items],
  )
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
      ...(requestReferences === undefined ? {} : { requestReferences }),
      taskNumbers,
      githubReferences,
      ...(requestItems === undefined ? {} : { requestItems }),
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
      requestReferences,
      requestItems,
      sessionIds,
      taskNumbers,
      githubReferences,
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
