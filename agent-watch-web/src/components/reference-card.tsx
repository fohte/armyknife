import '#components/reference-card.css'

import type { AnchorHTMLAttributes, ReactNode } from 'react'

import { ReferenceIcon, type ReferenceState } from '#components/reference-icon'

export type ReferenceCardContent = {
  // Icon path of the reference's kind; the state is named in the state row.
  icon: string
  reference: string
  side?: ReactNode
  status?: 'loading' | 'failed' | undefined
  title?: string | undefined
  state?: Pick<ReferenceState, 'color' | 'label'> | undefined
  meta?: ReactNode
  // What only some kinds have, such as answer options or a code excerpt.
  body?: ReactNode
  hint: string
  actionLabel: string
}

export function ReferenceCard({
  content,
  action,
}: {
  content: ReferenceCardContent
  // Set in the phone sheet, where a button replaces the mouse hint.
  action?: AnchorHTMLAttributes<HTMLAnchorElement> | undefined
}) {
  const { icon, reference, side, status, title, state, meta, body } = content
  const inSheet = action !== undefined

  return (
    <div className="reference-card" data-sheet={inSheet ? 'true' : undefined}>
      <div className="reference-card-heading">
        <ReferenceIcon path={icon} />
        <span className="reference-card-reference">{reference}</span>
        {side === undefined ? null : (
          <span className="reference-card-side">{side}</span>
        )}
      </div>
      {status === 'loading' ? (
        <div
          className="reference-card-loading"
          role="status"
          aria-label="Loading"
        >
          <span />
          <span />
        </div>
      ) : status === 'failed' ? (
        <div className="reference-card-message" role="status">
          <strong>Could not load the details</strong>
          <div>
            {inSheet
              ? 'The link still works.'
              : 'Hover again to retry. The link still works.'}
          </div>
        </div>
      ) : (
        <>
          {title === undefined ? null : (
            <div className="reference-card-title">{title}</div>
          )}
          {state === undefined ? null : (
            <div className="reference-card-state">
              <strong style={{ color: state.color }}>{state.label}</strong>
              {meta === undefined ? null : (
                <span className="reference-card-meta">{meta}</span>
              )}
            </div>
          )}
          {body}
        </>
      )}
      {inSheet ? (
        <div className="reference-card-action">
          <a {...action}>{content.actionLabel}</a>
        </div>
      ) : (
        <div className="reference-card-hint">{content.hint}</div>
      )}
    </div>
  )
}
