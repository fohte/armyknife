import '#components/later-group.css'

import { ChevronDown, CircleDot, GitPullRequest } from 'lucide-react'
import type { ReactNode } from 'react'

type LaterGroupTarget = {
  kind: 'pr' | 'task' | 'issue'
  href: string
  reference: string
  title: string
  state: 'Waiting'
}

type LaterGroupProps = {
  target: LaterGroupTarget
  sessionCount: string
  open: boolean
  size?: 'desktop' | 'phone'
  onToggle: () => void
  children: ReactNode
}

function ItemIcon({ target }: { target: LaterGroupTarget }) {
  if (target.kind === 'pr') {
    return (
      <GitPullRequest className="later-group-item-icon" aria-hidden="true" />
    )
  }
  if (target.kind === 'issue') {
    return <CircleDot className="later-group-item-icon" aria-hidden="true" />
  }
  return (
    <span
      className="later-group-item-icon later-group-item-icon--task"
      aria-hidden="true"
    >
      #
    </span>
  )
}

export function LaterGroup({
  target,
  sessionCount,
  open,
  size = 'desktop',
  onToggle,
  children,
}: LaterGroupProps) {
  const label = `Waiting for ${target.reference}`

  return (
    <section
      className="later-group"
      aria-label={label}
      data-size={size}
      data-open={open}
    >
      <header className="later-group-header">
        <button
          type="button"
          className="later-group-toggle"
          aria-label={`${open ? 'Fold' : 'Unfold'} this group`}
          aria-expanded={open}
          onClick={() => {
            onToggle()
          }}
        >
          <ChevronDown aria-hidden="true" />
        </button>
        <div className="later-group-items">
          <div className="later-group-item">
            <ItemIcon target={target} />
            <a
              className="later-group-link"
              href={target.href}
              title={`${target.reference} ${target.title}`}
            >
              <span className="later-group-reference">{target.reference}</span>{' '}
              {target.title}
            </a>
            <span className="later-group-state">{target.state}</span>
          </div>
        </div>
        <div
          className="later-group-counts"
          role="group"
          aria-label="Session count"
        >
          <span className="later-group-session-count">{sessionCount}</span>
        </div>
      </header>
      {open ? <ul className="later-group-sessions">{children}</ul> : null}
    </section>
  )
}
