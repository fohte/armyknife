import '#components/wait-palette.css'

import { Fragment } from 'react'

import { WaitConditionSelect } from '#components/wait-condition-select'
import type { WaitCandidate } from '#components/wait-palette-types'
import type { PullRequestCondition } from '#types'

type ConditionHandlers = {
  onConditionChange?:
    | ((candidate: WaitCandidate, condition: PullRequestCondition) => void)
    | undefined
  onEscape?: (() => void) | undefined
}

function ConditionText({
  candidate,
  onConditionChange,
  onEscape,
}: { candidate: WaitCandidate } & ConditionHandlers) {
  switch (candidate.kind) {
    case 'task':
      return candidate.number === undefined
        ? `${candidate.title} is closed`
        : `tq-${String(candidate.number)} is closed`
    case 'pull-request': {
      const subject =
        candidate.number === undefined
          ? candidate.title
          : `PR #${String(candidate.number)}`
      return (
        <>
          {subject} is{' '}
          <WaitConditionSelect
            subject={subject}
            condition={candidate.condition ?? 'merged'}
            onChange={(condition) => {
              onConditionChange?.(candidate, condition)
            }}
            onEscape={onEscape}
          />
        </>
      )
    }
    case 'issue':
      return candidate.number === undefined
        ? `${candidate.title} is closed`
        : `issue #${String(candidate.number)} is closed`
    case 'session': {
      const task = candidate.sessionDetails?.task
      return task === null || task === undefined
        ? `the tq task for session “${candidate.title}” is closed`
        : `tq-${String(task.number)} is closed`
    }
  }
}

function savedBlockersSentence(
  task: WaitCandidate,
  linkedSessionCount: number,
) {
  const taskReference =
    task.number === undefined ? 'its tq task' : `tq-${String(task.number)}`
  const sessionDescription =
    linkedSessionCount <= 0
      ? 'every active session on that task goes'
      : linkedSessionCount === 1
        ? 'its session goes'
        : linkedSessionCount === 2
          ? 'both of its sessions go'
          : `all ${String(linkedSessionCount)} of its sessions go`
  return `Saved on ${taskReference}, so ${sessionDescription} to Later.`
}

export function WaitPaletteSummary({
  candidates,
  task,
  linkedSessionCount,
  onConditionChange,
  onEscape,
}: {
  candidates: readonly WaitCandidate[]
  task: WaitCandidate
  linkedSessionCount: number
} & ConditionHandlers) {
  // A session and its task are one condition.
  const conditions = Array.from(
    new Map(
      candidates.map((candidate) => [
        candidate.reference ?? candidate.id,
        candidate,
      ]),
    ).values(),
  )
  return (
    <div aria-label="Wait summary" className="wait-palette-summary">
      <p>
        Waits until{' '}
        {conditions.map((candidate, index) => (
          <Fragment key={candidate.id}>
            {index === 0
              ? null
              : index === conditions.length - 1
                ? ' and '
                : ', '}
            <ConditionText
              candidate={candidate}
              onConditionChange={onConditionChange}
              onEscape={onEscape}
            />
          </Fragment>
        ))}
      </p>
      <p>{savedBlockersSentence(task, linkedSessionCount)}</p>
    </div>
  )
}
