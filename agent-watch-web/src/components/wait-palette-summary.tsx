import '#components/wait-palette.css'

import { Fragment } from 'react'

import { WaitConditionSelect } from '#components/wait-condition-select'
import {
  uniqueWaitConditions,
  waitConditionSeparator,
  waitConditionSubject,
  waitConditionText,
} from '#components/wait-condition-text'
import type {
  WaitCandidate,
  WaitPalettePendingTask,
} from '#components/wait-palette-types'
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
  if (candidate.kind !== 'pull-request') return waitConditionText(candidate)
  const subject = waitConditionSubject(candidate)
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

function pendingBlockersSentence(pending: WaitPalettePendingTask) {
  return pending.type === 'create'
    ? 'Will be saved on the new tq task, so only this session goes to Later.'
    : `Will be saved on tq-${String(pending.taskNumber)}, so all of its sessions go to Later.`
}

export function WaitPaletteSummary({
  candidates,
  task,
  pendingTask = null,
  linkedSessionCount,
  onConditionChange,
  onEscape,
}: {
  candidates: readonly WaitCandidate[]
  task: WaitCandidate | null
  pendingTask?: WaitPalettePendingTask | null
  linkedSessionCount: number
} & ConditionHandlers) {
  const conditions = uniqueWaitConditions(candidates)
  return (
    <div aria-label="Wait summary" className="wait-palette-summary">
      <p>
        Waits until{' '}
        {conditions.map((candidate, index) => (
          <Fragment key={candidate.id}>
            {waitConditionSeparator(index, conditions.length)}
            <ConditionText
              candidate={candidate}
              onConditionChange={onConditionChange}
              onEscape={onEscape}
            />
          </Fragment>
        ))}
      </p>
      {task !== null ? (
        <p>{savedBlockersSentence(task, linkedSessionCount)}</p>
      ) : pendingTask !== null ? (
        <p>{pendingBlockersSentence(pendingTask)}</p>
      ) : null}
    </div>
  )
}
