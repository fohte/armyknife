import '#components/wait-palette.css'
import '#components/wait-palette-session-candidates.css'

import { CircleDot, GitPullRequest } from 'lucide-react'
import { useMemo } from 'react'

import { HighlightedText } from '#components/highlighted-text'
import { SessionRow, type SessionRowData } from '#components/session-row'
import type { WaitCandidate } from '#components/wait-palette-types'
import type { SearchHit } from '#palette-search'
import {
  joinMarked,
  mark,
  type Marked,
  markNumber,
  plain,
} from '#search-highlight'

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

function candidateDescriptionParts(
  { kind, priority, parentTaskNumber, ciState, condition }: WaitCandidate,
  // The only searched part.
  repository: Marked | null,
): Array<string | Marked | null> | null {
  switch (kind) {
    case 'task':
      return [
        'tq task',
        priority === undefined ? null : `P${String(priority)}`,
        parentTaskNumber === undefined
          ? null
          : `subtask of tq-${String(parentTaskNumber)}`,
        'waits until it is closed',
      ]
    case 'pull-request':
      return [
        'PR',
        repository,
        ciStateLabel(ciState),
        `waits until it is ${condition ?? 'merged'}`,
      ]
    case 'issue':
      return ['issue', repository, 'waits until it is closed']
    case 'session':
      return null
  }
}

function candidateDescription(
  candidate: WaitCandidate,
  repository: Marked | null,
) {
  const parts = candidateDescriptionParts(candidate, repository)
  if (parts === null) return null
  return joinMarked(
    parts
      .filter((part) => part !== null)
      .map((part) => (typeof part === 'string' ? plain(part) : part)),
    ' · ',
  )
}

const NO_HITS: readonly SearchHit[] = []

// The two lines of a row that is not a session.
function CandidateCopy({ candidate }: { candidate: WaitCandidate }) {
  const { hits = NO_HITS, kind, number, title, repository } = candidate
  const reference = candidateReference(candidate)
  // Kept across renders that only move the active row.
  const marked = useMemo(
    () => ({
      reference:
        number === undefined
          ? null
          : joinMarked([
              plain(reference.slice(0, -String(number).length)),
              markNumber(hits, number, kind !== 'task'),
            ]),
      title: mark(hits, title),
      repository: repository === undefined ? null : mark(hits, repository),
    }),
    [hits, kind, number, reference, repository, title],
  )
  const description = candidateDescription(candidate, marked.repository)

  return (
    <span className="wait-palette-row-copy">
      <span className="wait-palette-row-title">
        {marked.reference === null ? null : (
          <code>
            <HighlightedText marked={marked.reference} />
          </code>
        )}
        <strong>
          <HighlightedText marked={marked.title} />
        </strong>
      </span>
      {description === null ? null : (
        <span className="wait-palette-row-detail">
          <HighlightedText marked={description} />
        </span>
      )}
    </span>
  )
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
  isMobile,
  onToggle,
  onActiveCandidateChange,
}: {
  candidate: WaitCandidate
  selected: boolean
  active: boolean
  isMobile: boolean
  onToggle?: ((candidate: WaitCandidate) => void) | undefined
  onActiveCandidateChange?: ((candidateId: string) => void) | undefined
}) {
  const session =
    candidate.kind === 'session' ? sessionRowData(candidate) : null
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
          hits={candidate.hits}
          isMobile={isMobile}
          picked={selected}
          session={session}
          showEmptyRepo={hasSessionDetails}
          showEmptyTask={hasSessionDetails}
          showAge={hasSessionDetails}
          showRole={hasSessionDetails}
          showStatus={hasSessionDetails || candidate.status !== undefined}
        />
      ) : (
        <>
          <span className="wait-palette-row-icon">
            <CandidateKindIcon kind={candidate.kind} />
          </span>
          <CandidateCopy candidate={candidate} />
          {selected ? (
            <span aria-hidden="true" className="wait-palette-row-check">
              ✓
            </span>
          ) : null}
        </>
      )}
    </div>
  )
}

export function WaitPaletteCandidateGroup({
  title,
  candidates,
  selectedIds,
  activeCandidateId,
  isMobile = false,
  onToggleCandidate,
  onActiveCandidateChange,
}: {
  title: string
  candidates: readonly WaitCandidate[]
  selectedIds: readonly string[]
  activeCandidateId: string | null
  isMobile?: boolean | undefined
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
            isMobile={isMobile}
            selected={selectedIds.includes(candidate.id)}
            onActiveCandidateChange={onActiveCandidateChange}
            onToggle={onToggleCandidate}
          />
        ))}
      </div>
    </section>
  )
}
