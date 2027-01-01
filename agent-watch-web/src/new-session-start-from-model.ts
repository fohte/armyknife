import {
  parseSearchTerms,
  type SearchDocument,
  searchGroups,
} from '#palette-search'

export type NewSessionStartFrom =
  | { kind: 'new-worktree' }
  | { kind: 'no-worktree' }
  | {
      kind: 'pull-request'
      number: number
      title: string
      branch: string
      isDraft: boolean
    }
  | { kind: 'branch'; branch: string }

export type StartFromBranch = {
  name: string
  lastCommittedAt: string
  hasWorktree: boolean
  sessionIds: string[]
}

export type StartFromLoadStatus = 'idle' | 'loading' | 'loaded' | 'failed'

export type StartFromPullRequest = {
  number: number
  title: string
  url: string
  branch: string
  isDraft: boolean
  updatedAt: string
}

export const DEFAULT_NEW_SESSION_START_FROM: NewSessionStartFrom = {
  kind: 'no-worktree',
}

export function startFromBranch(choice: NewSessionStartFrom) {
  switch (choice.kind) {
    case 'pull-request':
    case 'branch':
      return choice.branch
    case 'new-worktree':
    case 'no-worktree':
      return undefined
  }
}

export function startFromWorktree(choice: NewSessionStartFrom) {
  return choice.kind !== 'no-worktree'
}

export function startFromSessionCountText(count: number) {
  return count === 1 ? '1 session' : `${String(count)} sessions`
}

export function startFromBranchSummary(branch: StartFromBranch | undefined) {
  if (branch === undefined) return null
  if (branch.sessionIds.length > 0)
    return startFromSessionCountText(branch.sessionIds.length)
  return branch.hasWorktree ? 'has a worktree' : null
}

export function startFromBranchForSelection(
  value: NewSessionStartFrom,
  branches: readonly StartFromBranch[],
) {
  if (value.kind === 'branch' || value.kind === 'pull-request') {
    return branches.find(({ name }) => name === value.branch)
  }
  return undefined
}

export function startFromSelectionTitle(value: NewSessionStartFrom) {
  switch (value.kind) {
    case 'new-worktree':
      return 'New worktree from main'
    case 'no-worktree':
      return 'No worktree'
    case 'pull-request':
      return value.title
    case 'branch':
      return value.branch
  }
}

export function startFromPullRequestSubtitle(value: NewSessionStartFrom) {
  return value.kind === 'pull-request'
    ? `#${String(value.number)} ${value.branch}`
    : null
}

export function isNewSessionStartFrom(
  value: unknown,
): value is NewSessionStartFrom {
  if (
    typeof value !== 'object' ||
    value === null ||
    Array.isArray(value) ||
    !('kind' in value)
  )
    return false
  if (value.kind === 'new-worktree' || value.kind === 'no-worktree') return true
  if (
    value.kind === 'branch' &&
    'branch' in value &&
    typeof value.branch === 'string'
  )
    return true
  return (
    value.kind === 'pull-request' &&
    'number' in value &&
    typeof value.number === 'number' &&
    Number.isInteger(value.number) &&
    'title' in value &&
    typeof value.title === 'string' &&
    'branch' in value &&
    typeof value.branch === 'string' &&
    'isDraft' in value &&
    typeof value.isDraft === 'boolean'
  )
}

function pullRequestTargetFromUrl(query: string) {
  const match =
    /^https?:\/\/github\.com\/([^/]+)\/([^/]+)\/pull\/(\d+)(?:[/?#].*)?$/i.exec(
      query.trim(),
    )
  const owner = match?.[1]
  const repository = match?.[2]
  const number = match?.[3]
  if (owner === undefined || repository === undefined || number === undefined)
    return null
  return {
    owner: owner.toLowerCase(),
    repository: repository.toLowerCase(),
    number: Number(number),
  }
}

type SearchItem = StartFromPullRequest | StartFromBranch

function isPullRequest(item: SearchItem): item is StartFromPullRequest {
  return 'number' in item
}

function isBranch(item: SearchItem): item is StartFromBranch {
  return !isPullRequest(item)
}

function searchDocument(item: SearchItem): SearchDocument {
  return isPullRequest(item)
    ? {
        title: item.title,
        fields: [
          [8, item.title],
          [2, item.branch],
        ],
        numbers: [item.number],
        githubNumbers: true,
        tiesKeepOrder: true,
      }
    : {
        title: item.name,
        fields: [[8, item.name]],
        numbers: [],
        tiesKeepOrder: true,
      }
}

export function searchStartFrom(
  query: string,
  pullRequests: readonly StartFromPullRequest[],
  branches: readonly StartFromBranch[],
) {
  const urlTarget = pullRequestTargetFromUrl(query)
  if (urlTarget !== null) {
    return {
      pullRequests: pullRequests.filter((pullRequest) => {
        const target = pullRequestTargetFromUrl(pullRequest.url)
        return (
          target !== null &&
          target.owner === urlTarget.owner &&
          target.repository === urlTarget.repository &&
          target.number === urlTarget.number
        )
      }),
      branches: [],
    }
  }
  const [foundPullRequests = [], foundBranches = []] = searchGroups<SearchItem>(
    [pullRequests, branches],
    parseSearchTerms(query),
    searchDocument,
  )
  return {
    pullRequests: foundPullRequests.filter(isPullRequest),
    branches: foundBranches.filter(isBranch),
  }
}
