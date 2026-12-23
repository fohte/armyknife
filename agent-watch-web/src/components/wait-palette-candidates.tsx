import '#components/wait-palette.css'
import '#components/wait-palette-session-candidates.css'

import { Check, CircleDot, GitPullRequest } from 'lucide-react'

import {
  SessionAge,
  SessionRow,
  type SessionRowData,
} from '#components/session-row'
import type { WaitCandidate } from '#components/wait-palette-types'

export function waitCandidateDomId(candidateId: string) {
  return `wait-candidate-${encodeURIComponent(candidateId)}`
}

export function waitCandidateGroupDomId(title: string) {
  return `wait-candidate-group-${encodeURIComponent(title)}`
}

function candidateReference(candidate: WaitCandidate) {
  if (candidate.number === undefined) return ''
  switch (candidate.kind) {
    case 'task':
      return `tq-${String(candidate.number)}`
    case 'pull-request':
      return `PR #${String(candidate.number)}`
    case 'issue':
      return `issue #${String(candidate.number)}`
    case 'session':
      return ''
  }
}

function selectedCandidateReference(candidate: WaitCandidate) {
  if (candidate.number === undefined) {
    return candidate.title
  }
  switch (candidate.kind) {
    case 'task':
      return `tq-${String(candidate.number)}`
    case 'pull-request':
      return `PR #${String(candidate.number)}`
    case 'issue':
      return `issue #${String(candidate.number)}`
    case 'session':
      return candidate.title
  }
}

function candidateAccessibleName(candidate: WaitCandidate) {
  const reference = candidateReference(candidate)
  return [reference, candidate.title]
    .filter((part) => part.length > 0)
    .join(' ')
}

function sessionRowData(candidate: WaitCandidate): SessionRowData {
  if (candidate.sessionDetails !== undefined) return candidate.sessionDetails
  return {
    title: candidate.title,
    category: candidate.status?.replaceAll(' ', '_') ?? 'needs_action',
    kind: null,
    elapsedSeconds: 0,
    preview: null,
    task: null,
    repo: candidate.detail ?? '',
    branch: null,
  }
}

function CandidateKindIcon({ kind }: { kind: WaitCandidate['kind'] }) {
  switch (kind) {
    case 'task':
      return (
        <span aria-hidden="true" className="wait-palette-task-mark">
          #
        </span>
      )
    case 'pull-request':
      return <GitPullRequest aria-hidden="true" />
    case 'issue':
      return <CircleDot aria-hidden="true" />
    case 'session':
      return null
  }
}

function ciStateLabel(ciState: string | undefined) {
  switch (ciState) {
    case 'Waiting':
      return 'CI waiting'
    case 'InProgress':
      return 'CI running'
    case 'Successful':
      return 'CI passing'
    case 'Failed':
      return 'CI failed'
    default:
      return null
  }
}

function candidateDescription(candidate: WaitCandidate) {
  if (candidate.kind === 'task') {
    return [
      'tq task',
      candidate.priority === undefined
        ? null
        : `P${String(candidate.priority)}`,
      candidate.parentTaskNumber === undefined
        ? null
        : `subtask of tq-${String(candidate.parentTaskNumber)}`,
      'waits until it is closed',
    ]
      .filter((part): part is string => part !== null)
      .join(' · ')
  }
  if (candidate.kind === 'pull-request') {
    return [
      'PR',
      candidate.repository,
      ciStateLabel(candidate.ciState),
      `waits until it is ${candidate.condition ?? 'merged'}`,
    ]
      .filter((part): part is string => part !== undefined && part !== null)
      .join(' · ')
  }
  if (candidate.kind === 'issue') {
    return ['issue', candidate.repository, 'waits until it is closed']
      .filter((part): part is string => part !== undefined)
      .join(' · ')
  }
  return null
}

function CandidateChip({
  candidate,
  onRemove,
}: {
  candidate: WaitCandidate
  onRemove?: ((candidate: WaitCandidate) => void) | undefined
}) {
  const reference = selectedCandidateReference(candidate)
  return (
    <span className="wait-palette-chip">
      <span className="wait-palette-chip-title">{reference}</span>
      {onRemove === undefined ? null : (
        <button
          aria-label={`Remove ${reference}`}
          className="wait-palette-chip-remove"
          type="button"
          onClick={() => {
            onRemove(candidate)
          }}
        >
          ×
        </button>
      )}
    </span>
  )
}

export function WaitPaletteSelectedChips({
  candidates,
  onRemove,
}: {
  candidates: readonly WaitCandidate[]
  onRemove?: ((candidate: WaitCandidate) => void) | undefined
}) {
  return (
    <div aria-label="Waiting for" className="wait-palette-selected">
      {candidates.map((candidate) => (
        <CandidateChip
          key={candidate.id}
          candidate={candidate}
          onRemove={onRemove}
        />
      ))}
    </div>
  )
}

function CandidateRow({
  candidate,
  selected,
  active,
  onToggle,
  onActiveCandidateChange,
}: {
  candidate: WaitCandidate
  selected: boolean
  active: boolean
  onToggle?: ((candidate: WaitCandidate) => void) | undefined
  onActiveCandidateChange?: ((candidateId: string) => void) | undefined
}) {
  const rightContent =
    candidate.disabled === true ? (
      <span className="wait-palette-row-disabled">No tq task</span>
    ) : selected ? (
      <span className="wait-palette-row-check">
        <Check aria-hidden="true" />
      </span>
    ) : active ? (
      <kbd className="wait-palette-row-space">Space</kbd>
    ) : null
  const isSession = candidate.kind === 'session'
  const session = isSession ? sessionRowData(candidate) : null
  const hasSessionDetails = candidate.sessionDetails !== undefined

  return (
    <div
      aria-disabled={candidate.disabled === true ? true : undefined}
      aria-label={candidateAccessibleName(candidate)}
      aria-selected={selected}
      className={`wait-palette-row${candidate.kind === 'session' ? ' wait-palette-row--session' : ''}`}
      data-active={active || undefined}
      data-candidate-id={candidate.id}
      data-selected={selected || undefined}
      id={waitCandidateDomId(candidate.id)}
      role="option"
      onMouseDown={(event) => {
        event.preventDefault()
      }}
      onClick={() => {
        if (candidate.disabled === true) return
        onActiveCandidateChange?.(candidate.id)
        onToggle?.(candidate)
      }}
    >
      {session !== null ? (
        <SessionRow
          density="compact"
          session={session}
          showEmptyRepo={hasSessionDetails}
          showEmptyTask={hasSessionDetails}
          showAge={false}
          showRole={hasSessionDetails}
          showStatus={hasSessionDetails || candidate.status !== undefined}
        />
      ) : (
        <>
          <span className="wait-palette-row-icon">
            <CandidateKindIcon kind={candidate.kind} />
          </span>
          <span className="wait-palette-row-copy">
            <span className="wait-palette-row-title">
              {candidate.number === undefined ? null : (
                <code>{candidateReference(candidate)}</code>
              )}
              <strong>{candidate.title}</strong>
            </span>
            {candidateDescription(candidate) === null ? null : (
              <span className="wait-palette-row-detail">
                {candidateDescription(candidate)}
              </span>
            )}
          </span>
        </>
      )}
      {isSession &&
      (candidate.sessionDetails !== undefined ||
        candidate.waitsForTask !== undefined) ? (
        <span className="wait-palette-session-side">
          {candidate.sessionDetails === undefined ? null : (
            <SessionAge
              elapsedSeconds={candidate.sessionDetails.elapsedSeconds}
              sessionId={candidate.sessionDetails.id}
            />
          )}
          {candidate.waitsForTask === undefined ? null : (
            <span className="wait-palette-session-wait">
              {candidate.waitsForTask}
            </span>
          )}
        </span>
      ) : null}
      {rightContent}
    </div>
  )
}

export function WaitPaletteCandidateGroup({
  title,
  candidates,
  selectedIds,
  activeCandidateId,
  onToggleCandidate,
  onActiveCandidateChange,
}: {
  title: string
  candidates: readonly WaitCandidate[]
  selectedIds: readonly string[]
  activeCandidateId: string | null
  onToggleCandidate?: ((candidate: WaitCandidate) => void) | undefined
  onActiveCandidateChange?: ((candidateId: string) => void) | undefined
}) {
  if (candidates.length === 0) return null

  return (
    <section className="wait-palette-group" aria-label={title}>
      <h3>{title}</h3>
      <div
        aria-multiselectable="true"
        aria-label={title}
        className="wait-palette-options"
        id={waitCandidateGroupDomId(title)}
        role="listbox"
      >
        {candidates.map((candidate) => (
          <CandidateRow
            key={candidate.id}
            active={candidate.id === activeCandidateId}
            candidate={candidate}
            selected={selectedIds.includes(candidate.id)}
            onActiveCandidateChange={onActiveCandidateChange}
            onToggle={onToggleCandidate}
          />
        ))}
      </div>
    </section>
  )
}
