import '#components/nav-session-list.css'

import { type CSSProperties, useSyncExternalStore } from 'react'

import { useSessionElapsedStore } from '#components/session-elapsed-context'
import { SessionAge } from '#components/session-row'
import { SessionStatus } from '#components/session-status'
import {
  buildNavRepositories,
  countStaleSessions,
  type NavRow,
  navStarredSessions,
} from '#nav-session-tree'
import { getPageClockTime, subscribeToPageClock } from '#page-clock'
import type { Session } from '#types'
import type { NavFolds } from '#use-nav-folds'

function depthStyle(depth: number) {
  const style: CSSProperties & { '--nav-depth': number } = {
    '--nav-depth': depth,
  }
  return style
}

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
      : session.elapsedSeconds +
          Math.floor(Math.max(0, getPageClockTime() - startedAt) / 1_000)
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
  })
  const sessionItem = (
    session: Session,
    depth: number,
    fold: { collapsed: boolean } | null,
  ) => {
    const open = session.id === openSession?.id
    return (
      <li
        key={session.id}
        className={`nav-row nav-session-row${open ? ' is-open' : ''}${session.unread ? ' is-unread' : ''}`}
        style={depthStyle(depth)}
      >
        {fold === null ? null : (
          <button
            type="button"
            className="nav-fold-button"
            aria-expanded={!fold.collapsed}
            aria-label={`Child sessions of ${session.title}`}
            onClick={() => {
              folds.toggleParent(session.id)
            }}
          >
            <span aria-hidden="true">{fold.collapsed ? '▸' : '▾'}</span>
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
  }
  const rowItem = (row: NavRow) => {
    if (row.type === 'session') {
      return sessionItem(
        row.session,
        row.depth,
        row.hasChildren ? { collapsed: row.collapsed } : null,
      )
    }
    return (
      <li
        key={`${row.type}:${row.key}`}
        className="nav-row nav-more-row"
        style={depthStyle(row.depth)}
      >
        <button
          type="button"
          className="nav-row-button"
          onClick={() => {
            folds.toggleMore(row.key)
          }}
        >
          <span className="nav-row-caret" aria-hidden="true">
            {row.type === 'more' ? '▸' : '▾'}
          </span>
          {row.type === 'more' ? `${String(row.count)} more` : 'Show less'}
        </button>
      </li>
    )
  }

  return (
    <>
      <section className="starred-nav" aria-labelledby="starred-nav-title">
        <h2 id="starred-nav-title" className="nav-list-heading">
          Starred
        </h2>
        <ul>
          {navStarredSessions(sessions, openSession).map((session) =>
            sessionItem(session, 0, null),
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
