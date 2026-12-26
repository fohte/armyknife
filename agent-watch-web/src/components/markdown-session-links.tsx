import {
  createContext,
  type ReactNode,
  useContext,
  useMemo,
  useRef,
} from 'react'

import type { CardType } from '#card-references'
import { reuseEqualValue } from '#components/conversation-message-sharing'
import {
  findCardKeys,
  findGithubReferences,
  findTaskNumbers,
  findTaskUrlIds,
  type TasksById,
} from '#components/markdown-references'
import { useReferenceKeys, useReferenceValues } from '#reference-store'
import { ReferencedItemsContext } from '#referenced-items'
import { ReferencedSessionsContext } from '#referenced-sessions'
import type { SessionLinkTarget } from '#types'

type MarkdownSessionLinksValue = {
  isMobile?: boolean | undefined
  sessionIds: ReadonlySet<string>
  // The tasks, GitHub items and cards that become links where session IDs do.
  taskNumbers?: ReadonlySet<string>
  githubReferences?: ReadonlySet<string>
  cardKeys?: ReadonlySet<string>
  tasksById?: TasksById
  // Looks up the tasks, GitHub items and cards that a message mentions.
  requestItems?: (markdown: string, writerId: string | null) => void
  onSelectSession?: (id: string) => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  // Goes to a proposal or to-do: opens it above the reply field if it waits, or
  // scrolls to its card.
  onSelectCard?: (sessionId: string, type: CardType, seq: number) => void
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
  onSelectCard,
  webUis = [],
  onOpenWebUi,
}: Omit<
  MarkdownSessionLinksValue,
  | 'sessionIds'
  | 'taskNumbers'
  | 'githubReferences'
  | 'cardKeys'
  | 'tasksById'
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
  const cardKeys = useReferenceKeys(items?.cards)
  const tasksById = useReferenceValues(items?.taskIds)
  const requestItems = useMemo(
    () =>
      items === null
        ? undefined
        : (markdown: string, writerId: string | null) => {
            items.tasks.request(findTaskNumbers(markdown))
            for (const id of findTaskUrlIds(markdown)) {
              // `load` also asks again for an ID whose lookup has failed.
              void items.taskIds.load(id).then((task) => {
                if (task !== null) items.tasks.request([String(task.number)])
              })
            }
            items.github.request(findGithubReferences(markdown))
            items.cards.request(findCardKeys(markdown, writerId))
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
    onSelectCard,
    onSelectMessage,
    onSelectSession,
  })
  callbacksRef.current = {
    onOpenWebUi,
    onSelectCard,
    onSelectMessage,
    onSelectSession,
  }
  const stableCallbacks = useMemo(
    () => ({
      onOpenWebUi: (webUi: WebUiLinkTarget, url: string) =>
        callbacksRef.current.onOpenWebUi?.(webUi, url),
      onSelectCard: (sessionId: string, type: CardType, seq: number) =>
        callbacksRef.current.onSelectCard?.(sessionId, type, seq),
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
      cardKeys,
      tasksById,
      ...(requestItems === undefined ? {} : { requestItems }),
      ...(onSelectSession === undefined
        ? {}
        : { onSelectSession: stableCallbacks.onSelectSession }),
      ...(onSelectMessage === undefined
        ? {}
        : { onSelectMessage: stableCallbacks.onSelectMessage }),
      ...(onSelectCard === undefined
        ? {}
        : { onSelectCard: stableCallbacks.onSelectCard }),
      ...(onOpenWebUi === undefined
        ? {}
        : { onOpenWebUi: stableCallbacks.onOpenWebUi }),
    }),
    [
      onOpenWebUi !== undefined,
      onSelectCard !== undefined,
      onSelectMessage !== undefined,
      isMobile,
      onSelectSession !== undefined,
      requestReferences,
      requestItems,
      sessionIds,
      taskNumbers,
      githubReferences,
      cardKeys,
      tasksById,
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

// Keyed by lowercased session ID.
export function useCurrentSessionLinkTargets() {
  return useContext(CurrentSessionLinkTargetsContext)
}

export function useCurrentSessionLinkTarget(id: string) {
  return useCurrentSessionLinkTargets().get(id.toLowerCase())
}
