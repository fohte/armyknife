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
  unknownSessionState,
} from '#components/session-reference-state'
import { useReference } from '#reference-store'
import { ReferencedSessionsContext } from '#referenced-sessions'
import { toSessionLinkTarget } from '#session-link-targets'
import type { SessionLinkTarget } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

type SessionLinkBaseProps = {
  children: ReactNode
  onSelectSession?: ((id: string) => void) | undefined
  open?: boolean | undefined
  title?: string | undefined
  // Shows the state icon and the session title in place of the children.
  titled?: boolean | undefined
  sheet?: boolean | undefined
}

export type SessionLinkProps = SessionLinkBaseProps &
  (
    | { session: SessionLinkTarget; sessionId?: never }
    | { sessionId: string; session?: never }
  )

function getSessionLinkTarget(props: SessionLinkProps) {
  if (props.sessionId !== undefined) {
    return { id: props.sessionId, fallback: undefined }
  }
  return { id: props.session.id, fallback: props.session }
}

const shortSessionId = (id: string) => id.slice(0, 8)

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

export function SessionLink(props: SessionLinkProps) {
  const { id: sessionId, fallback } = getSessionLinkTarget(props)
  const { children, onSelectSession, open, title, titled, sheet } = props
  const currentSession = useCurrentSessionLinkTarget(sessionId)
  const references = useContext(ReferencedSessionsContext)
  // The heading of a peer message passes its session, and only a reference in
  // text changes with the session being closed or missing from the list.
  const isTextReference = props.sessionId !== undefined
  const lookup = useReference(
    references?.store,
    isTextReference && currentSession === undefined ? sessionId : null,
  )
  const session =
    currentSession ??
    fallback ??
    (lookup?.status === 'found' ? toSessionLinkTarget(lookup.value) : undefined)
  const pending =
    lookup?.status === 'loading' || lookup?.status === 'failed'
      ? lookup.status
      : undefined
  if (session === undefined && pending === undefined) return <>{children}</>

  const targetId = session?.id ?? sessionId
  const endedAt = isTextReference ? session?.endedAt : undefined
  const closed = endedAt !== undefined
  const state = closed
    ? closedSessionState
    : session === undefined
      ? unknownSessionState
      : sessionReferenceState(session)
  const sessionTitle =
    session === undefined || session.title === '' ? undefined : session.title
  // The view's handler opens only the sessions of its Inbox, which leaves out
  // ended ones.
  const openSession =
    isTextReference &&
    references !== null &&
    (currentSession === undefined || currentSession.isEnded === true)
      ? references.open
      : onSelectSession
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
      href={`?session=${encodeURIComponent(targetId)}`}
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
      anchorTitle={title}
      {...(titled === true
        ? {
            state,
            // A session without a title is told apart by its ID.
            ...(sessionTitle === undefined
              ? { identifier: shortSessionId(targetId) }
              : { title: sessionTitle }),
          }
        : { children })}
    />
  )
}
