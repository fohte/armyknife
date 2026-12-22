import '#components/session-link.css'

import { type ReactNode, useContext } from 'react'

import {
  getCommandPaletteModifierLabel,
  getCommandPaletteShortcut,
} from '#command-palette-shortcut'
import { formatElapsedTime } from '#components/format-elapsed-time'
import { useCurrentSessionLinkTarget } from '#components/markdown-session-links'
import type { ReferenceCardContent } from '#components/reference-card'
import { ReferenceLink } from '#components/reference-link'
import { RepositoryLabel } from '#components/repository-label'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import { SessionLinkElapsedSecondsContext } from '#components/session-link-elapsed-seconds'
import {
  sessionBubbleIcon,
  sessionReferenceState,
} from '#components/session-reference-state'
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

export function SessionLink(props: SessionLinkProps) {
  const { id: sessionId, fallback } = getSessionLinkTarget(props)
  const { children, onSelectSession, open, title, titled, sheet } = props
  const currentSession = useCurrentSessionLinkTarget(sessionId)
  const session = currentSession ?? fallback
  if (session === undefined) return <>{children}</>

  const state = sessionReferenceState(session)
  const sessionTitle = session.title === '' ? undefined : session.title
  const openBesideModifier = getCommandPaletteModifierLabel(
    getCommandPaletteShortcut(navigator.platform),
  )
  const card: ReferenceCardContent = {
    icon: sessionBubbleIcon,
    reference:
      session.task === null
        ? shortSessionId(session.id)
        : taskReference(session.task),
    side:
      session.repo.length > 0 ? (
        <RepositoryLabel
          className="session-link-repository"
          repository={session.repo}
        />
      ) : undefined,
    title: sessionTitle,
    state,
    meta: <SessionDetail session={session} />,
    hint: `Click to open · ${openBesideModifier}-click to open beside`,
    actionLabel: 'Open session',
  }

  return (
    <ReferenceLink
      href={`?session=${encodeURIComponent(session.id)}`}
      newTab={onSelectSession !== undefined}
      onOpen={
        onSelectSession === undefined
          ? undefined
          : () => {
              onSelectSession(session.id)
            }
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
              ? { identifier: shortSessionId(session.id) }
              : { title: sessionTitle }),
          }
        : { children })}
    />
  )
}
