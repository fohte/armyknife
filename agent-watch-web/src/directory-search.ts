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
  const recent = candidates.filter(({ source }) => source === 'recent')
  // An empty search box lists only the recent ones.
  if (query.trim() === '') return recent
  const found = searchGroups(
    [recent, candidates.filter(({ source }) => source === 'repo')],
    parseSearchTerms(query),
    describeDirectory,
  ).flat()
  const listed = new Set(found.map(({ path }) => path))
  return [...found, ...pathMatches.filter(({ path }) => !listed.has(path))]
}
