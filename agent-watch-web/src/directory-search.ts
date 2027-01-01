import type { SessionDirectory } from '#new-session-api'
import {
  parseSearchTerms,
  type SearchDocument,
  searchGroups,
} from '#palette-search'

export function isPathQuery(query: string) {
  return query === '~' || query.startsWith('~/') || query.startsWith('/')
}

function describeDirectory({ path }: SessionDirectory): SearchDocument {
  // Candidates are repositories at `<root>/<host>/<owner>/<repo>`.
  const segments = path.split('/').slice(-3)
  const name = segments.at(-1) ?? path
  return {
    title: name,
    fields: [
      [8, name],
      [2, segments.join('/')],
    ],
    numbers: [],
    tiesKeepOrder: true,
  }
}

// The result is in the order of the list's headings, which the highlight
// moves through.
export function searchDirectories(
  candidates: readonly SessionDirectory[],
  pathMatches: readonly SessionDirectory[],
  query: string,
): SessionDirectory[] {
  // A typed path that exists is what Enter has to choose, so nothing goes above.
  if (pathMatches.length > 0) return [...pathMatches]
  const recent = candidates.filter(({ source }) => source === 'recent')
  // An empty search box lists only the recent ones.
  if (query.trim() === '') return recent
  return searchGroups(
    [recent, candidates.filter(({ source }) => source === 'repo')],
    parseSearchTerms(query),
    describeDirectory,
  ).flat()
}
