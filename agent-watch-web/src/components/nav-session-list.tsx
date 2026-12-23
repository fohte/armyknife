import '#components/nav-session-list.css'

import {
  type CSSProperties,
  memo,
  useCallback,
  useRef,
  useSyncExternalStore,
} from 'react'

import { useSessionElapsedStore } from '#components/session-elapsed-context'
import { SessionAge } from '#components/session-row'
import { SessionStatus } from '#components/session-status'
import {
  buildNavRepositories,
  countStaleSessions,
  type NavRow,
  navStarredSessions,
} from '#nav-session-tree'
import { getElapsedOffsetSeconds, subscribeToPageClock } from '#page-clock'
import type { Session } from '#types'
import type { NavFolds } from '#use-nav-folds'

function depthStyle(depth: number) {
  const style: CSSProperties & { '--nav-depth': number } = {
    '--nav-depth': depth,
  }
  return style
}

type NavSessionRowProps = {
  session: Session
  depth: number
  open: boolean
  // Undefined for a row without children.
  collapsed?: boolean | undefined
  onSelectSession: (id: string) => void
  onToggleParent: (id: string) => void
}

// Memoized because every unended session is listed, and most of them are
// unchanged by a feed update.
const NavSessionRow = memo(function NavSessionRow({
  session,
  depth,
  open,
  collapsed,
  onSelectSession,
  onToggleParent,
}: NavSessionRowProps) {
  return (
    <li
      className={`nav-row nav-session-row${open ? ' is-open' : ''}${session.unread ? ' is-unread' : ''}`}
      style={depthStyle(depth)}
    >
      {collapsed === undefined ? null : (
        <button
          type="button"
          className="nav-fold-button"
          aria-expanded={!collapsed}
          aria-label={`Child sessions of ${session.title}`}
          onClick={() => {
            onToggleParent(session.id)
          }}
        >
          <span aria-hidden="true">{collapsed ? '▸' : '▾'}</span>
        </button>
      )}
      <button
        type="button"
        className="nav-row-button"
        aria-current={open ? 'true' : undefined}
        onClick={() => {
          onSelectSession(session.id)
        }}
      >
        {collapsed === undefined ? (
          // As wide as the fold button, to line up with the rows that have one.
          <span className="nav-row-caret" aria-hidden="true" />
        ) : null}
        <SessionStatus session={session} />
        <span className="nav-row-title" title={session.title}>
          {session.title}
        </span>
        <SessionAge
          elapsedSeconds={session.elapsedSeconds}
          sessionId={session.id}
        />
      </button>
    </li>
  )
})

type NavSessionListProps = {
  sessions: readonly Session[]
  // The session whose conversation is on screen.
  openSession?: Session | undefined
  folds: NavFolds
  onSelectSession: (id: string) => void
}

export function NavSessionList({
  sessions,
  openSession,
  folds,
  onSelectSession,
}: NavSessionListProps) {
  const elapsedStore = useSessionElapsedStore()
  // Read from the same clock as the age each row shows.
  const ageSeconds = (session: Session) => {
    const startedAt = elapsedStore?.getStartedAt(session.id) ?? null
    return startedAt === null
      ? session.elapsedSeconds
      : session.elapsedSeconds + getElapsedOffsetSeconds(startedAt)
  }
  const countStale = () => countStaleSessions(sessions, ageSeconds)
  useSyncExternalStore(subscribeToPageClock, countStale, countStale)

  const repositories = buildNavRepositories({
    sessions,
    openSession,
    ageSeconds,
    collapsedRepositories: folds.collapsedRepositories,
    collapsedParents: folds.collapsedParents,
    expandedMores: folds.expandedMores,
    expandedDelegates: folds.expandedDelegates,
  })
  // The callbacks are new on each render; rows get stable ones so that they
  // stay memoized.
  const callbacks = useRef({ onSelectSession, folds })
  callbacks.current = { onSelectSession, folds }
  const selectSession = useCallback((id: string) => {
    callbacks.current.onSelectSession(id)
  }, [])
  const toggleParent = useCallback((id: string) => {
    callbacks.current.folds.toggleParent(id)
  }, [])
  const sessionItem = (
    session: Session,
    depth: number,
    collapsed?: boolean,
  ) => (
    <NavSessionRow
      key={session.id}
      session={session}
      depth={depth}
      open={session.id === openSession?.id}
      collapsed={collapsed}
      onSelectSession={selectSession}
      onToggleParent={toggleParent}
    />
  )
  // A row that shows or hides other rows.
  const toggleItem = ({
    itemKey,
    depth,
    expanded,
    label,
    announceState,
    onClick,
  }: {
    itemKey: string
    depth: number
    expanded: boolean
    label: string
    // False where the label already says what pressing does.
    announceState: boolean
    onClick: () => void
  }) => (
    <li
      key={itemKey}
      className="nav-row nav-more-row"
      style={depthStyle(depth)}
    >
      <button
        type="button"
        className="nav-row-button"
        aria-expanded={announceState ? expanded : undefined}
        onClick={onClick}
      >
        <span className="nav-row-caret" aria-hidden="true">
          {expanded ? '▾' : '▸'}
        </span>
        {label}
      </button>
    </li>
  )
  const rowItem = (row: NavRow) => {
    if (row.type === 'session') {
      return sessionItem(
        row.session,
        row.depth,
        row.hasChildren ? row.collapsed : undefined,
      )
    }
    if (row.type === 'delegates') {
      return toggleItem({
        itemKey: `delegates:${row.parentId}`,
        depth: row.depth,
        expanded: row.expanded,
        label: `${String(row.count)} ${row.count === 1 ? 'delegate' : 'delegates'}`,
        announceState: true,
        onClick: () => {
          folds.toggleDelegates(row.parentId)
        },
      })
    }
    return toggleItem({
      // Shared by "N more" and "Show less" so that the button keeps focus.
      itemKey: `toggle:${row.key}`,
      depth: row.depth,
      expanded: row.type === 'less',
      label: row.type === 'more' ? `${String(row.count)} more` : 'Show less',
      announceState: false,
      onClick: () => {
        folds.toggleMore(row.key)
      },
    })
  }

  return (
    <>
      <section className="starred-nav" aria-labelledby="starred-nav-title">
        <h2 id="starred-nav-title" className="nav-list-heading">
          Starred
        </h2>
        <ul>
          {navStarredSessions(sessions, openSession).map((session) =>
            sessionItem(session, 0),
          )}
        </ul>
      </section>
      <section
        className="repository-nav"
        aria-labelledby="repository-nav-title"
      >
        <h2 id="repository-nav-title" className="nav-list-heading">
          Repositories
        </h2>
        {repositories.map((repository) => (
          <ul key={repository.key} aria-label={repository.label}>
            <li className="nav-row nav-repository-row">
              <button
                type="button"
                className="nav-row-button"
                aria-expanded={!repository.collapsed}
                onClick={() => {
                  folds.toggleRepository(repository.key)
                }}
              >
                <span className="nav-row-caret" aria-hidden="true">
                  {repository.collapsed ? '▸' : '▾'}
                </span>
                <span
                  className="nav-row-title"
                  title={repository.key || repository.label}
                >
                  {repository.label}
                </span>
                {repository.needsActionCount === 0 ? null : (
                  <span
                    className="nav-row-count"
                    role="img"
                    aria-label={`${String(repository.needsActionCount)} need action`}
                  >
                    {repository.needsActionCount}
                  </span>
                )}
              </button>
            </li>
            {repository.rows.map(rowItem)}
          </ul>
        ))}
      </section>
    </>
  )
}
