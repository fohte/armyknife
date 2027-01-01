import { requestJson } from '#api-requests'
import type { EncodedAttachment } from '#components/use-attachments'
import { postNewSession } from '#new-session-http'
import type {
  StartFromBranch,
  StartFromPullRequest,
} from '#new-session-start-from-model'
import type { SkillSuggestion } from '#types'

export type SessionDirectory = {
  path: string
  // Absent from drafts saved by earlier versions.
  displayPath?: string
  source: 'recent' | 'repo' | 'path'
  lastUsedAt?: string
}

export type SessionEngine = 'claude' | 'codex'

export type SessionModelOption = {
  id: string
  label: string
  defaultEffort: string | null
  efforts: string[]
}

export type SessionModelOptions = {
  defaultModel: string | null
  defaultEffort: string | null
  models: SessionModelOption[]
}

export type LaunchSessionRequest = {
  directory: string
  engine: SessionEngine
  worktree: boolean
  branch?: string
  vibe?: true
  model?: string
  reasoningEffort?: string
  initialMessage?: string
  attachments?: EncodedAttachment[]
}

type LaunchSessionResponse = { launchId: string }

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function isSessionDirectory(value: unknown): value is SessionDirectory {
  return (
    isRecord(value) &&
    typeof value['path'] === 'string' &&
    (value['displayPath'] === undefined ||
      typeof value['displayPath'] === 'string') &&
    (value['lastUsedAt'] === undefined ||
      typeof value['lastUsedAt'] === 'string') &&
    (value['source'] === 'recent' ||
      value['source'] === 'repo' ||
      value['source'] === 'path')
  )
}

function isDirectoriesResponse(
  value: unknown,
): value is { directories: SessionDirectory[] } {
  return (
    isRecord(value) &&
    Array.isArray(value['directories']) &&
    value['directories'].every(isSessionDirectory)
  )
}

function isSkillSuggestionsResponse(
  value: unknown,
): value is { skills: SkillSuggestion[] } {
  return (
    isRecord(value) &&
    Array.isArray(value['skills']) &&
    value['skills'].every(
      (skill) =>
        isRecord(skill) &&
        typeof skill['name'] === 'string' &&
        typeof skill['description'] === 'string',
    )
  )
}

function isLaunchSessionResponse(
  value: unknown,
): value is LaunchSessionResponse {
  return isRecord(value) && typeof value['launchId'] === 'string'
}

function isSessionModelOptions(value: unknown): value is SessionModelOptions {
  return (
    isRecord(value) &&
    (typeof value['defaultModel'] === 'string' ||
      value['defaultModel'] === null) &&
    (typeof value['defaultEffort'] === 'string' ||
      value['defaultEffort'] === null) &&
    Array.isArray(value['models']) &&
    value['models'].every(
      (model) =>
        isRecord(model) &&
        typeof model['id'] === 'string' &&
        typeof model['label'] === 'string' &&
        (typeof model['defaultEffort'] === 'string' ||
          model['defaultEffort'] === null) &&
        Array.isArray(model['efforts']) &&
        model['efforts'].every((effort) => typeof effort === 'string'),
    )
  )
}

function isStartFromBranch(value: unknown): value is StartFromBranch {
  return (
    isRecord(value) &&
    typeof value['name'] === 'string' &&
    typeof value['lastCommittedAt'] === 'string' &&
    typeof value['hasWorktree'] === 'boolean' &&
    Array.isArray(value['sessionIds']) &&
    value['sessionIds'].every((id) => typeof id === 'string')
  )
}

function isStartFromPullRequest(value: unknown): value is StartFromPullRequest {
  return (
    isRecord(value) &&
    typeof value['number'] === 'number' &&
    Number.isInteger(value['number']) &&
    typeof value['title'] === 'string' &&
    typeof value['url'] === 'string' &&
    typeof value['branch'] === 'string' &&
    typeof value['isDraft'] === 'boolean' &&
    typeof value['updatedAt'] === 'string'
  )
}

function isStartFromBranchesResponse(
  value: unknown,
): value is { branches: StartFromBranch[] } {
  return (
    isRecord(value) &&
    Array.isArray(value['branches']) &&
    value['branches'].every(isStartFromBranch)
  )
}

function isStartFromPullRequestsResponse(
  value: unknown,
): value is { pullRequests: StartFromPullRequest[] } {
  return (
    isRecord(value) &&
    Array.isArray(value['pullRequests']) &&
    value['pullRequests'].every(isStartFromPullRequest)
  )
}

// Without `path`, every candidate. With it, that directory alone if it exists.
export function getSessionDirectories(path?: string) {
  const suffix =
    path === undefined ? '' : `?${new URLSearchParams({ path }).toString()}`
  return requestJson(`/api/directories${suffix}`, isDirectoriesResponse).map(
    ({ directories }) => directories,
  )
}

export function getSessionSkillSuggestions(
  engine: SessionEngine,
  directory: string | null,
) {
  const search = new URLSearchParams({ engine })
  if (directory !== null) search.set('directory', directory)
  return requestJson(
    `/api/skill-suggestions?${search.toString()}`,
    isSkillSuggestionsResponse,
  ).map(({ skills }) => skills)
}

export function getSessionModelOptions(engine: SessionEngine) {
  const search = new URLSearchParams({ engine })
  return requestJson(
    `/api/model-options?${search.toString()}`,
    isSessionModelOptions,
  )
}

function isVibeAccessResponse(value: unknown): value is { allowed: boolean } {
  return isRecord(value) && typeof value['allowed'] === 'boolean'
}

export function getVibeAccess(directory: string) {
  const search = new URLSearchParams({ directory })
  return requestJson(
    `/api/vibe-access?${search.toString()}`,
    isVibeAccessResponse,
  ).map(({ allowed }) => allowed)
}

export function getStartFromBranches(directory: string) {
  const search = new URLSearchParams({ directory })
  return requestJson(
    `/api/branches?${search.toString()}`,
    isStartFromBranchesResponse,
  ).map(({ branches }) => branches)
}

export function getStartFromPullRequests(directory: string) {
  const search = new URLSearchParams({ directory })
  return requestJson(
    `/api/pull-requests?${search.toString()}`,
    isStartFromPullRequestsResponse,
  ).map(({ pullRequests }) => pullRequests)
}

export function launchSession(request: LaunchSessionRequest) {
  const { initialMessage, model, reasoningEffort, attachments, ...fields } =
    request
  const body = {
    ...fields,
    ...(model === undefined ? {} : { model }),
    ...(reasoningEffort === undefined ? {} : { reasoningEffort }),
    ...(initialMessage === undefined || initialMessage.trim().length === 0
      ? {}
      : { initialMessage }),
    ...(attachments === undefined || attachments.length === 0
      ? {}
      : { attachments }),
  }
  return postNewSession(body, isLaunchSessionResponse)
}
