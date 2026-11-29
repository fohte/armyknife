import { Check, CircleDot, GitPullRequest, X } from 'lucide-react'

import { SessionRow } from '#components/session-row'
import type {
  WaitCandidate,
  WaitCandidateKind,
} from '#components/wait-palette-types'

function candidateReference(candidate: WaitCandidate) {
  if (candidate.number === undefined) {
    return candidate.kind === 'session' ? 'Session' : ''
  }
  return candidate.kind === 'pull-request'
    ? `PR #${String(candidate.number)}`
    : `#${String(candidate.number)}`
}

function CandidateKindIcon({ kind }: { kind: WaitCandidateKind }) {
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
        : `subtask of #${String(candidate.parentTaskNumber)}`,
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
      'waits until it is merged',
    ]
      .filter((part): part is string => part !== undefined && part !== null)
      .join(' · ')
  }
  if (candidate.kind === 'issue') {
    return ['Issue', candidate.repository, 'waits until it is closed']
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
  return (
    <span className="wait-palette-chip">
      <CandidateKindIcon kind={candidate.kind} />
      {candidateReference(candidate).length === 0 ? null : (
        <code className="wait-palette-chip-reference">
          {candidateReference(candidate)}
        </code>
      )}
      <span className="wait-palette-chip-title" title={candidate.title}>
        {candidate.title}
      </span>
      {onRemove === undefined ? null : (
        <button
          aria-label={`Remove ${candidateReference(candidate)}${candidateReference(candidate).length === 0 ? '' : ' '}${candidate.title}`}
          className="wait-palette-chip-remove"
          type="button"
          onClick={() => {
            onRemove(candidate)
          }}
        >
          <X aria-hidden="true" />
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
  onActiveCandidateChange,
  onToggle,
}: {
  candidate: WaitCandidate
  selected: boolean
  active: boolean
  onActiveCandidateChange?: ((candidateId: string) => void) | undefined
  onToggle?: ((candidate: WaitCandidate) => void) | undefined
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

  return (
    <button
      aria-pressed={selected}
      className={`wait-palette-row${candidate.kind === 'session' ? ' wait-palette-row--session' : ''}`}
      data-active={active || undefined}
      data-candidate-id={candidate.id}
      data-selected={selected || undefined}
      disabled={candidate.disabled}
      type="button"
      onClick={() => onToggle?.(candidate)}
      onFocus={() => onActiveCandidateChange?.(candidate.id)}
      onMouseEnter={() => onActiveCandidateChange?.(candidate.id)}
    >
      {candidate.kind === 'session' && candidate.sessionDetails ? (
        <SessionRow
          density="full"
          session={candidate.sessionDetails}
          {...(candidate.waitsForTask === undefined
            ? {}
            : { metaSuffix: candidate.waitsForTask })}
        />
      ) : (
        <>
          <span className="wait-palette-row-icon">
            <CandidateKindIcon kind={candidate.kind} />
          </span>
          <span className="wait-palette-row-copy">
            <span className="wait-palette-row-title">
              {candidate.number === undefined ? null : (
                <code>
                  {candidate.kind === 'pull-request' ? 'PR ' : ''}#
                  {String(candidate.number)}
                </code>
              )}
              <strong data-wait-candidate-title="">{candidate.title}</strong>
            </span>
            {candidateDescription(candidate) === null ? null : (
              <span className="wait-palette-row-detail">
                {candidateDescription(candidate)}
              </span>
            )}
          </span>
        </>
      )}
      {rightContent}
    </button>
  )
}

export function WaitPaletteCandidateGroup({
  title,
  candidates,
  selectedIds,
  activeCandidateId,
  onActiveCandidateChange,
  onToggleCandidate,
}: {
  title: string
  candidates: readonly WaitCandidate[]
  selectedIds: readonly string[]
  activeCandidateId: string | null
  onActiveCandidateChange?: ((candidateId: string) => void) | undefined
  onToggleCandidate?: ((candidate: WaitCandidate) => void) | undefined
}) {
  if (candidates.length === 0) return null

  return (
    <section className="wait-palette-group" aria-label={title}>
      <h3>{title}</h3>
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
    </section>
  )
}
