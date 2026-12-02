import '#components/later-group.css'

import { ChevronDown, CircleDot, GitPullRequest } from 'lucide-react'
import type { ReactNode } from 'react'

type LaterGroupItem = {
  id: string
  kind: 'pr' | 'task' | 'issue'
  href: string
  reference: string
  title: string
  state: 'Waiting' | 'Done' | 'Failed'
  status: 'waiting' | 'done' | 'failed'
}

type LaterGroupProps = {
  items: readonly LaterGroupItem[]
  sessionCount: string
  leftCount?: string
  open: boolean
  size?: 'desktop' | 'phone'
  onToggle: () => void
  children: ReactNode
}

function ItemIcon({ item }: { item: LaterGroupItem }) {
  if (item.status === 'done') {
    return (
      <span className="later-group-item-icon" aria-hidden="true">
        ✓
      </span>
    )
  }
  if (item.status === 'failed') {
    return (
      <span className="later-group-item-icon" aria-hidden="true">
        !
      </span>
    )
  }
  if (item.kind === 'pr') {
    return (
      <GitPullRequest className="later-group-item-icon" aria-hidden="true" />
    )
  }
  if (item.kind === 'issue') {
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
  items,
  sessionCount,
  leftCount,
  open,
  size = 'desktop',
  onToggle,
  children,
}: LaterGroupProps) {
  const label = `Waiting for ${items.map((item) => item.reference).join(' and ')}`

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
          {items.map((item) => (
            <div
              className="later-group-item"
              data-status={item.status}
              key={item.id}
            >
              <ItemIcon item={item} />
              <a
                className="later-group-link"
                href={item.href}
                title={`${item.reference} ${item.title}`}
              >
                <span className="later-group-reference">{item.reference}</span>{' '}
                {item.title}
              </a>
              <span className="later-group-state">{item.state}</span>
            </div>
          ))}
        </div>
        <div
          className="later-group-counts"
          role="group"
          aria-label="Wait progress"
        >
          {leftCount === undefined ? null : (
            <span className="later-group-left-count">{leftCount}</span>
          )}
          <span className="later-group-session-count">{sessionCount}</span>
        </div>
      </header>
      {open ? <ul className="later-group-sessions">{children}</ul> : null}
    </section>
  )
}
