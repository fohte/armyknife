import type { WaitCandidate } from '#components/wait-palette-types'

export type WaitPaletteScope = 'all' | 'sessions' | 'tasks' | 'issues-and-prs'

export const WAIT_PALETTE_SCOPES: readonly (readonly [
  WaitPaletteScope,
  string,
])[] = [
  ['all', 'All'],
  ['sessions', 'Sessions'],
  ['tasks', 'tq tasks #'],
  ['issues-and-prs', 'Issues and PRs'],
]

export function visibleCandidateGroups({
  searching,
  scope,
  candidates,
  relatedCandidates,
  recentCandidates,
}: {
  searching: boolean
  scope: WaitPaletteScope
  candidates: readonly WaitCandidate[]
  relatedCandidates: readonly WaitCandidate[]
  recentCandidates: readonly WaitCandidate[]
}) {
  const matchesScope = (candidate: WaitCandidate) => {
    if (scope === 'all') return true
    if (scope === 'sessions') return candidate.kind === 'session'
    if (scope === 'tasks') return candidate.kind === 'task'
    return candidate.kind === 'issue' || candidate.kind === 'pull-request'
  }
  const groups: { title: string; candidates: readonly WaitCandidate[] }[] =
    searching
      ? [
          {
            title: 'TQ TASKS',
            candidates: candidates.filter(
              (candidate) =>
                candidate.kind === 'task' &&
                matchesScope(candidate) &&
                (scope !== 'all' || candidate.listedAsSession !== true),
            ),
          },
          {
            title: 'ISSUES AND PRS',
            candidates: candidates.filter(
              (candidate) =>
                (candidate.kind === 'issue' ||
                  candidate.kind === 'pull-request') &&
                matchesScope(candidate),
            ),
          },
          {
            title: 'SESSIONS',
            candidates: candidates.filter(
              (candidate) =>
                candidate.kind === 'session' && matchesScope(candidate),
            ),
          },
        ]
      : [
          {
            title: 'RELATED TO THIS SESSION',
            candidates: relatedCandidates.filter(matchesScope),
          },
          {
            title: 'RECENT',
            candidates: recentCandidates.filter(matchesScope),
          },
        ]
  return groups.filter((group) => group.candidates.length > 0)
}
