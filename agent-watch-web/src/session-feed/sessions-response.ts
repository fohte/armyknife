import { err, ok, type Result } from 'neverthrow'

import {
  isUntilDone,
  isUntilDoneResult,
} from '#components/conversation-pane-response'
import { isUntilDoneTarget } from '#components/conversation-pane-response/until-done-targets'
import {
  isPullRequest,
  isSessionTask,
  isWaitingItem,
  isWorkTypeDisplay,
} from '#session-record-validation'
import type { Session, SessionsResponse } from '#types'
import { isVibeMode } from '#vibe-mode'

export type SessionsFeedResponse =
  | {
      mode: 'full'
      token: string
      revision: number
      sessions: Session[]
    }
  | {
      mode: 'delta'
      token: string
      revision: number
      updatedSessions: Session[]
      removedSessionIds: string[]
      sessionOrder: string[]
    }

export type CurrentSessions = {
  token: string
  response: SessionsResponse
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function isSession(value: unknown): value is Session {
  if (!isRecord(value)) {
    return false
  }

  const category = value['category']
  const kind = value['kind']
  const task = value['task']
  const pullRequest = value['pullRequest']
  const pullRequests = value['pullRequests']
  const validTask = task === null || isSessionTask(task)
  const validPullRequest = pullRequest === null || isPullRequest(pullRequest)
  const validPullRequests =
    pullRequests === undefined ||
    (Array.isArray(pullRequests) && pullRequests.every(isPullRequest))

  return (
    typeof value['id'] === 'string' &&
    (value['isEnded'] === undefined || typeof value['isEnded'] === 'boolean') &&
    (value['isArchived'] === undefined ||
      typeof value['isArchived'] === 'boolean') &&
    (value['isClosed'] === undefined ||
      typeof value['isClosed'] === 'boolean') &&
    (value['isSweepSignaled'] === undefined ||
      typeof value['isSweepSignaled'] === 'boolean') &&
    (value['launchId'] === undefined ||
      value['launchId'] === null ||
      typeof value['launchId'] === 'string') &&
    typeof value['isPaused'] === 'boolean' &&
    (value['restartWhenIdle'] === undefined ||
      typeof value['restartWhenIdle'] === 'boolean') &&
    (value['isTurnRunning'] === undefined ||
      typeof value['isTurnRunning'] === 'boolean') &&
    (value['activityStatus'] === undefined ||
      value['activityStatus'] === 'working' ||
      value['activityStatus'] === 'waiting' ||
      value['activityStatus'] === 'stopped') &&
    (value['waitingReason'] === undefined ||
      value['waitingReason'] === null ||
      typeof value['waitingReason'] === 'string') &&
    (value['waitingForBackgroundTasks'] === undefined ||
      typeof value['waitingForBackgroundTasks'] === 'boolean') &&
    (value['runningTaskCounts'] === undefined ||
      (isRecord(value['runningTaskCounts']) &&
        typeof value['runningTaskCounts']['backgroundTasks'] === 'number' &&
        typeof value['runningTaskCounts']['subagents'] === 'number')) &&
    (value['hasSessionTree'] === undefined ||
      typeof value['hasSessionTree'] === 'boolean') &&
    (value['reviewDocumentIds'] === undefined ||
      (Array.isArray(value['reviewDocumentIds']) &&
        value['reviewDocumentIds'].every((id) => typeof id === 'string'))) &&
    (value['pendingCardRevision'] === undefined ||
      typeof value['pendingCardRevision'] === 'string') &&
    (value['untilDone'] === undefined || isUntilDone(value['untilDone'])) &&
    (value['untilDoneResult'] === undefined ||
      isUntilDoneResult(value['untilDoneResult'])) &&
    (value['untilDoneNeedsAction'] === undefined ||
      typeof value['untilDoneNeedsAction'] === 'boolean') &&
    (value['agentWait'] === undefined ||
      (isRecord(value['agentWait']) &&
        Array.isArray(value['agentWait']['targets']) &&
        value['agentWait']['targets'].every(isUntilDoneTarget))) &&
    (value['workType'] === undefined ||
      value['workType'] === null ||
      typeof value['workType'] === 'string') &&
    (value['workTypeNavLabel'] === undefined ||
      value['workTypeNavLabel'] === null ||
      typeof value['workTypeNavLabel'] === 'string') &&
    (value['workTypeDisplay'] === undefined ||
      value['workTypeDisplay'] === null ||
      isWorkTypeDisplay(value['workTypeDisplay'])) &&
    typeof category === 'string' &&
    (kind === null || typeof kind === 'string') &&
    typeof value['title'] === 'string' &&
    (value['preview'] === null || typeof value['preview'] === 'string') &&
    (value['updatedAt'] === undefined ||
      typeof value['updatedAt'] === 'string') &&
    typeof value['elapsedSeconds'] === 'number' &&
    typeof value['unread'] === 'boolean' &&
    validTask &&
    typeof value['repo'] === 'string' &&
    (value['vibeMode'] === undefined || isVibeMode(value['vibeMode'])) &&
    validPullRequest &&
    validPullRequests &&
    [value['waitingItems'], value['unlistedWaitingItems']].every(
      (items) =>
        items === undefined ||
        (Array.isArray(items) && items.every(isWaitingItem)),
    )
  )
}

function isSessionArray(value: unknown): value is Session[] {
  return Array.isArray(value) && value.every(isSession)
}

function isStringArray(value: unknown): value is string[] {
  return (
    Array.isArray(value) && value.every((entry) => typeof entry === 'string')
  )
}

export function isSessionsFeedResponse(
  value: unknown,
): value is SessionsFeedResponse {
  if (
    !isRecord(value) ||
    typeof value['token'] !== 'string' ||
    value['token'].length === 0 ||
    typeof value['revision'] !== 'number'
  ) {
    return false
  }

  if (value['mode'] === 'full') {
    return isSessionArray(value['sessions'])
  }

  return (
    value['mode'] === 'delta' &&
    isSessionArray(value['updatedSessions']) &&
    isStringArray(value['removedSessionIds']) &&
    isStringArray(value['sessionOrder'])
  )
}

export function applySessionsFeedResponse(
  body: SessionsFeedResponse,
  current: CurrentSessions | null,
): Result<CurrentSessions, Error> {
  if (body.mode === 'full') {
    const response: SessionsResponse = {
      revision: body.revision,
      sessions: body.sessions,
    }
    return ok({ token: body.token, response })
  }

  if (current === null) {
    return err(new Error('Session delta arrived before a full response'))
  }

  const sessionsById = new Map<string, Session>()
  for (const session of current.response.sessions) {
    sessionsById.set(session.id, session)
  }
  for (const id of body.removedSessionIds) {
    sessionsById.delete(id)
  }
  for (const session of body.updatedSessions) {
    sessionsById.set(session.id, session)
  }

  const sessions: Session[] = []
  for (const id of body.sessionOrder) {
    const session = sessionsById.get(id)
    if (session === undefined) {
      return err(new Error('Session delta is invalid'))
    }
    sessions.push(session)
  }
  if (
    new Set(body.sessionOrder).size !== body.sessionOrder.length ||
    sessions.length !== sessionsById.size
  ) {
    return err(new Error('Session delta is invalid'))
  }

  const response: SessionsResponse = {
    revision: body.revision,
    sessions,
  }
  return ok({ token: body.token, response })
}
