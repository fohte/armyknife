import {
  type AsyncAction,
  type AsyncActionOutcome,
  runningStatusFor,
  type StartAsyncActionOptions,
} from '#async-action-model'

export function createAsyncAction(
  id: number,
  options: StartAsyncActionOptions,
): AsyncAction {
  return {
    id,
    kind: options.kind,
    sessionId: options.sessionId,
    sessionTitle: options.sessionTitle,
    status: runningStatusFor(options.kind),
    ...(options.command === undefined ? {} : { command: options.command }),
    ...(options.queuedPromptId === undefined
      ? {}
      : { queuedPromptId: options.queuedPromptId }),
    ...(options.commandMessageText === undefined
      ? {}
      : { commandMessageText: options.commandMessageText }),
    ...(options.initialMessage === undefined
      ? {}
      : { initialMessage: options.initialMessage }),
    ...(options.engine === undefined ? {} : { engine: options.engine }),
    ...(options.repo === undefined ? {} : { repo: options.repo }),
    ...(options.discardable === true ? { discardable: true } : {}),
    ...(options.reviewDocumentAction === undefined
      ? {}
      : { reviewDocumentAction: options.reviewDocumentAction }),
    ...(options.reviewDocumentId === undefined
      ? {}
      : { reviewDocumentId: options.reviewDocumentId }),
    ...(options.pullRequestNumber === undefined
      ? {}
      : { pullRequestNumber: options.pullRequestNumber }),
    ...(options.pullRequestOwner === undefined
      ? {}
      : { pullRequestOwner: options.pullRequestOwner }),
    ...(options.pullRequestRepo === undefined
      ? {}
      : { pullRequestRepo: options.pullRequestRepo }),
    ...(options.pullRequestHeadSha === undefined
      ? {}
      : { pullRequestHeadSha: options.pullRequestHeadSha }),
    ...(options.positionedAt === undefined
      ? {}
      : { positionedAt: options.positionedAt }),
    ...(options.untilDoneTarget === undefined
      ? {}
      : { untilDoneTarget: options.untilDoneTarget }),
    ...(options.workTypeName === undefined
      ? {}
      : { workTypeName: options.workTypeName }),
    ...(options.runningTitle === undefined
      ? {}
      : { runningTitle: options.runningTitle }),
    createdAt: options.createdAt ?? Date.now(),
  }
}

export function finishAsyncAction(
  action: AsyncAction,
  outcome: AsyncActionOutcome,
  completedAt: number,
): AsyncAction {
  const next: AsyncAction = {
    ...action,
    status: outcome.status,
    completedAt,
  }
  if ('result' in outcome) next.result = outcome.result
  if ('message' in outcome) next.message = outcome.message
  if ('title' in outcome) {
    next.title = outcome.title
    next.notes = outcome.notes
  }
  if ('error' in outcome) next.error = outcome.error
  else delete next.error
  if ('retryable' in outcome) {
    next.retryable = outcome.retryable
  } else {
    delete next.retryable
  }
  if ('checks' in outcome) {
    next.checks = outcome.checks
  } else {
    delete next.checks
  }
  if ('exitCode' in outcome) {
    next.exitCode = outcome.exitCode
  } else {
    delete next.exitCode
  }
  if ('commandOutputIndex' in outcome) {
    next.commandOutputIndex = outcome.commandOutputIndex
  } else {
    delete next.commandOutputIndex
  }
  if ('undelivered' in outcome) {
    next.undelivered = outcome.undelivered
  } else {
    delete next.undelivered
  }
  return next
}
