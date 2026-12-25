import '#components/session-link.css'

import { type ReactNode, useContext } from 'react'

import {
  getCommandPaletteModifierLabel,
  getCommandPaletteShortcut,
} from '#command-palette-shortcut'
import { formatElapsedTime } from '#components/format-elapsed-time'
import { formatLastUsed } from '#components/format-last-used'
import { useCurrentSessionLinkTarget } from '#components/markdown-session-links'
import type { ReferenceCardContent } from '#components/reference-card'
import { ReferenceLink } from '#components/reference-link'
import { RepositoryLabel } from '#components/repository-label'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import { SessionLinkElapsedSecondsContext } from '#components/session-link-elapsed-seconds'
import {
  closedSessionState,
  sessionBubbleIcon,
  sessionReferenceState,
  shortSessionId,
  unknownSessionState,
} from '#components/session-reference-state'
import { sessionHref, useSessionOpener } from '#components/use-session-opener'
import { useReference } from '#reference-store'
import { ReferencedSessionsContext } from '#referenced-sessions'
import { toSessionLinkTarget } from '#session-link-targets'
import type { SessionLinkTarget } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

export type SessionLinkProps = {
  children: ReactNode
  sessionId: string
  onSelectSession?: ((id: string) => void) | undefined
  open?: boolean | undefined
  // Shows the state icon and the session title in place of the children.
  titled?: boolean | undefined
  // The title to show until the session is looked up.
  fallbackTitle?: string | undefined
  sheet?: boolean | undefined
}

function taskReference(task: NonNullable<SessionLinkTarget['task']>) {
  const priority =
    task.priority === null || task.priority === undefined
      ? ''
      : `P${String(task.priority)} `
  return `${priority}tq-${String(task.number)}`
}

// Reads the timer here so that only an open card re-renders on each tick.
function SessionDetail({ session }: { session: SessionLinkTarget }) {
  const elapsedSecondsById = useContext(SessionLinkElapsedSecondsContext)
  const startedAt = useSessionElapsedStartedAt(session.id)
  const elapsedSeconds =
    elapsedSecondsById.get(session.id) ?? session.elapsedSeconds
  const preview = session.preview ?? ''
  return (
    <>
      {preview}
      {preview.length > 0 && elapsedSeconds !== undefined ? ' · ' : null}
      {elapsedSeconds === undefined ? null : startedAt === null ? (
        formatElapsedTime(elapsedSeconds)
      ) : (
        <LiveElapsedLabel
          elapsedSeconds={elapsedSeconds}
          startedAt={startedAt}
        />
      )}
    </>
  )
}

function LiveElapsedLabel({
  elapsedSeconds,
  startedAt,
}: {
  elapsedSeconds: number
  startedAt: number
}) {
  const elapsedOffsetSeconds = useLiveElapsedOffsetSeconds(startedAt)
  return formatElapsedTime(elapsedSeconds + elapsedOffsetSeconds)
}

// Rendered with the card, so the age is current.
function EndedAgo({ endedAt }: { endedAt: string }) {
  return formatLastUsed(endedAt, new Date())
}

function cardMeta(
  session: SessionLinkTarget,
  endedAt: string | null | undefined,
) {
  if (endedAt === undefined) return <SessionDetail session={session} />
  return endedAt === null ? undefined : <EndedAgo endedAt={endedAt} />
}

export function SessionLink({
  children,
  sessionId,
  onSelectSession,
  open,
  titled,
  fallbackTitle,
  sheet,
}: SessionLinkProps) {
  const currentSession = useCurrentSessionLinkTarget(sessionId)
  const references = useContext(ReferencedSessionsContext)
  const sessionOpener = useSessionOpener(onSelectSession)
  const lookup = useReference(
    references?.store,
    currentSession === undefined ? sessionId : null,
  )
  const session =
    currentSession ??
    (lookup?.status === 'found' ? toSessionLinkTarget(lookup.value) : undefined)
  const pending =
    lookup?.status === 'loading' || lookup?.status === 'failed'
      ? lookup.status
      : undefined
  if (session === undefined && pending === undefined) return <>{children}</>

  const targetId = session?.id ?? sessionId
  const endedAt = session?.endedAt
  const closed = endedAt !== undefined
  const state = closed
    ? closedSessionState
    : session === undefined
      ? unknownSessionState
      : sessionReferenceState(session)
  const sessionTitle =
    session === undefined || session.title === '' ? undefined : session.title
  const openSession = sessionOpener(currentSession)
  const openBesideModifier = getCommandPaletteModifierLabel(
    getCommandPaletteShortcut(navigator.platform),
  )
  const card: ReferenceCardContent = {
    icon: sessionBubbleIcon,
    reference:
      session === undefined || session.task === null
        ? shortSessionId(targetId)
        : taskReference(session.task),
    side:
      session !== undefined && session.repo.length > 0 ? (
        <RepositoryLabel
          className="session-link-repository"
          repository={session.repo}
        />
      ) : undefined,
    status: pending,
    title: sessionTitle,
    state: session === undefined ? undefined : state,
    meta: session === undefined ? undefined : cardMeta(session, endedAt),
    hint: closed
      ? 'Click to read the conversation'
      : `Click to open · ${openBesideModifier}-click to open beside`,
    actionLabel: closed ? 'Read the conversation' : 'Open session',
  }

  return (
    <ReferenceLink
      href={sessionHref(targetId)}
      newTab={openSession !== undefined}
      onOpen={
        openSession === undefined
          ? undefined
          : () => {
              openSession(targetId)
            }
      }
      onShowCard={
        pending === 'failed'
          ? () => {
              references?.store.retry(sessionId)
            }
          : undefined
      }
      card={card}
      open={open}
      sheet={sheet}
      {...(titled === true
        ? {
            state,
            // A session without a title is told apart by its ID.
            ...(sessionTitle !== undefined
              ? { title: sessionTitle }
              : session === undefined && fallbackTitle !== undefined
                ? { title: fallbackTitle }
                : { identifier: shortSessionId(targetId) }),
          }
        : { children })}
    />
  )
}
