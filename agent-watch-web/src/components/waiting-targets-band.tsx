import '#components/waiting-targets-band.css'
import '#components/reference-link.css'

import { Button } from '@fohte/ui/button'
import { Hourglass } from 'lucide-react'
import { useId, useState } from 'react'

import { pullRequestStates, taskStates } from '#components/item-reference-state'
import { ReferenceIcon, type ReferenceState } from '#components/reference-icon'
import type { UntilDoneTarget } from '#types'
import {
  untilDoneTargetHref,
  untilDoneTargetReference,
  untilDoneTargetRepository,
} from '#until-done-presentation'

// Callers must not pass issues, failed targets, or changes-requested pull
// requests.
function waitLabel(target: UntilDoneTarget) {
  const done = target.state === 'resolved'
  if (target.kind === 'tq_task') {
    return done ? 'Completed' : 'Waiting for completion'
  }
  if (target.condition === 'approved') {
    return done ? 'Approved' : 'Waiting for approval'
  }
  return done ? 'Merged' : 'Waiting for merge'
}

function targetState(target: UntilDoneTarget): ReferenceState {
  const done = target.state === 'resolved'
  if (target.kind === 'tq_task') {
    return {
      icon: taskStates.todo.icon,
      color: 'var(--aw-color-neutral)',
      label: done ? 'Completed' : 'To do',
    }
  }
  return done && target.condition !== 'approved'
    ? pullRequestStates.merged
    : pullRequestStates.open
}

function TargetLink({ target }: { target: UntilDoneTarget }) {
  const state = targetState(target)
  const reference = untilDoneTargetReference(target)
  const repository = untilDoneTargetRepository(target)
  const identifier =
    repository === null ? reference : reference.replace(/^PR /, repository)
  return (
    <a
      className={`reference-link waiting-targets-band-link${target.state === 'resolved' ? ' is-done' : ''}`}
      href={untilDoneTargetHref(target)}
      target="_blank"
      rel="noopener noreferrer"
    >
      <ReferenceIcon
        className="reference-link-icon"
        path={state.icon}
        color={state.color}
        label={state.label}
      />
      <span className="reference-link-identifier">{identifier}</span>
      {/* The title of a target that was never looked up is its short identifier. */}
      {target.title === identifier ? null : ` ${target.title}`}
    </a>
  )
}

function Separator() {
  return (
    <span className="waiting-targets-band-separator" aria-hidden="true">
      ·
    </span>
  )
}

export function WaitingTargetsBand({
  targets,
  isMobile = false,
  defaultExpanded = false,
}: {
  targets: readonly UntilDoneTarget[]
  isMobile?: boolean
  defaultExpanded?: boolean
}) {
  const [isExpanded, setIsExpanded] = useState(defaultExpanded)
  const listId = useId()
  const remaining = targets.filter((target) => target.state !== 'resolved')
  const next = remaining[0]
  const many = targets.length > 1
  const isOpen = many && isExpanded

  return (
    <section
      className={`waiting-targets-band${isMobile ? ' is-mobile' : ''}`}
      aria-label="Conversation status"
      role="status"
    >
      <div className="waiting-targets-band-row">
        <div className="waiting-targets-band-copy">
          <div className="waiting-targets-band-head">
            <Hourglass aria-hidden="true" size={isMobile ? 16 : 14} />
            <strong>
              {many || next === undefined ? 'Waiting' : waitLabel(next)}
            </strong>
            {many ? (
              <>
                <Separator />
                <span className="waiting-targets-band-progress">
                  {`${String(targets.length - remaining.length)} of ${String(targets.length)} done`}
                </span>
              </>
            ) : null}
            {isMobile && many ? null : (
              <>
                <Separator />
                <span className="waiting-targets-band-resumes">
                  Resumes automatically
                </span>
              </>
            )}
          </div>
          {isOpen || next === undefined ? null : (
            <div className="waiting-targets-band-next">
              <TargetLink target={next} />
              {remaining.length > 1 ? (
                <span className="waiting-targets-band-more">
                  {`+${String(remaining.length - 1)}`}
                </span>
              ) : null}
            </div>
          )}
        </div>
        {many ? (
          <Button
            className="waiting-targets-band-toggle"
            type="button"
            variant="plain"
            aria-label="Show everything this session waits for"
            aria-expanded={isOpen}
            aria-controls={listId}
            onClick={() => {
              setIsExpanded((expanded) => !expanded)
            }}
          >
            {isOpen ? '▾' : '›'}
          </Button>
        ) : null}
      </div>
      {isOpen ? (
        <div id={listId}>
          <ul className="waiting-targets-band-list">
            {targets.map((target, index) => (
              // One pull request can be waited on for its merge and its approval.
              <li key={`${target.id} ${String(index)}`}>
                <span className="waiting-targets-band-item">
                  <TargetLink target={target} />
                </span>
                {isMobile ? null : <Separator />}
                <span
                  className={`waiting-targets-band-wait${target.state === 'resolved' ? ' is-done' : ''}`}
                >
                  {waitLabel(target)}
                </span>
              </li>
            ))}
          </ul>
          {isMobile ? (
            <p className="waiting-targets-band-foot">
              Resumes automatically when all are done
            </p>
          ) : null}
        </div>
      ) : null}
    </section>
  )
}
