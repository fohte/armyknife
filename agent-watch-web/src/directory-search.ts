import type { SessionDirectory } from '#new-session-api'
import {
  parseSearchTerms,
  type SearchDocument,
  searchGroups,
} from '#palette-search'

export function isPathQuery(query: string) {
  return query === '~' || query.startsWith('~/') || query.startsWith('/')
}

// The end of `path` that is searched: candidates are repositories at
// `<root>/<host>/<owner>/<repo>`.
export function searchedPath(path: string) {
  return path.split('/').slice(-3).join('/')
}

export function describeDirectory({ path }: SessionDirectory): SearchDocument {
  const searched = searchedPath(path)
  const name = searched.split('/').at(-1) ?? path
  return {
    title: name,
    fields: [
      [8, name],
      [2, searched],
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
