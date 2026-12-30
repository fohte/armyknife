import {
  type NewSessionStartFrom,
  type StartFromBranch,
  startFromBranchSummary,
  type StartFromPullRequest,
  startFromSelectionTitle,
} from '#new-session-start-from-model'

type FixedChoice = Extract<
  NewSessionStartFrom,
  { kind: 'new-worktree' | 'no-worktree' }
>

export type StartFromOption =
  | FixedChoice
  | { kind: 'pull-request'; pullRequest: StartFromPullRequest }
  | { kind: 'branch'; branch: StartFromBranch }

export function optionValue(option: StartFromOption): NewSessionStartFrom {
  if (option.kind === 'pull-request') {
    const { number, title, branch, isDraft } = option.pullRequest
    return { kind: 'pull-request', number, title, branch, isDraft }
  }
  if (option.kind === 'branch')
    return { kind: 'branch', branch: option.branch.name }
  return option
}

export function optionLabel(option: StartFromOption) {
  if (option.kind === 'pull-request') return option.pullRequest.title
  if (option.kind === 'branch') return option.branch.name
  return startFromSelectionTitle(option)
}

export function optionSubtitle(
  option: StartFromOption,
  branchByName: ReadonlyMap<string, StartFromBranch>,
) {
  if (option.kind === 'pull-request') {
    const { number, branch } = option.pullRequest
    const summary = startFromBranchSummary(branchByName.get(branch))
    return [`#${String(number)} ${branch}`, summary]
      .filter((part): part is string => part !== null)
      .join(' · ')
  }
  if (option.kind === 'branch')
    return startFromBranchSummary(option.branch) ?? ''
  return ''
}

export function optionUpdatedAt(option: StartFromOption) {
  if (option.kind === 'pull-request') return option.pullRequest.updatedAt
  if (option.kind === 'branch') return option.branch.lastCommittedAt
  return null
}

export function optionKey(option: StartFromOption) {
  if (option.kind === 'pull-request')
    return `pr-${String(option.pullRequest.number)}`
  if (option.kind === 'branch') return `branch-${option.branch.name}`
  return option.kind
}
