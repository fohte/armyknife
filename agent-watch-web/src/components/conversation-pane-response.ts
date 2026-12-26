import { hasValidOptionalProposalAnswer } from '#components/conversation-pane-response/proposal-answer'
import { hasValidOptionalSettledPermissions } from '#components/conversation-pane-response/settled-permissions'
import {
  hasValidOptionalFileNames,
  hasValidOptionalTodoResolution,
} from '#components/conversation-pane-response/todo-resolution'
import {
  hasValidOptionalUntilDoneTargets,
  isUntilDoneTarget,
} from '#components/conversation-pane-response/until-done-targets'
import { isJsonValue } from '#json-value'
import type {
  BackgroundTask,
  ChatItem,
  ConversationResponse,
  JsonValue,
  PendingCard,
  SessionActions,
  SkillSuggestion,
  ToolFailure,
  ToolGroupItem,
  UntilDone,
  UntilDoneResult,
} from '#types'
import { isVibeMode } from '#vibe-mode'

export { isSessionTreeResponse } from '#components/conversation-pane-response/session-tree'
export { isReviewDocumentSummaryList } from '#components/review-document-summary'

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function isUntilDone(value: unknown): value is UntilDone {
  return (
    isRecord(value) &&
    typeof value['waiting'] === 'boolean' &&
    (value['taskId'] === undefined || typeof value['taskId'] === 'string') &&
    Array.isArray(value['targets']) &&
    value['targets'].every(isUntilDoneTarget) &&
    (value['waiting']
      ? typeof value['taskId'] === 'string'
      : value['targets'].length === 0)
  )
}

export function isUntilDoneResult(value: unknown): value is UntilDoneResult {
  return (
    isRecord(value) &&
    (value['outcome'] === 'resumed' || value['outcome'] === 'failed') &&
    typeof value['taskId'] === 'string' &&
    Array.isArray(value['targets']) &&
    value['targets'].every(isUntilDoneTarget) &&
    typeof value['occurredAt'] === 'string' &&
    Number.isFinite(Date.parse(value['occurredAt'])) &&
    (value['reason'] === undefined || typeof value['reason'] === 'string')
  )
}

function hasValidOptionalTimestamp(value: Record<string, unknown>): boolean {
  return (
    value['timestamp'] === undefined || typeof value['timestamp'] === 'string'
  )
}

function hasValidOptionalId(value: Record<string, unknown>): boolean {
  return value['id'] === undefined || typeof value['id'] === 'string'
}

function hasValidOptionalSessionEndedAt(
  value: Record<string, unknown>,
): boolean {
  return (
    value['sessionEndedAt'] === undefined ||
    typeof value['sessionEndedAt'] === 'string'
  )
}

function isUserContentPart(value: unknown): boolean {
  if (!isRecord(value) || typeof value['type'] !== 'string') return false
  if (value['type'] === 'text') return typeof value['text'] === 'string'
  if (value['type'] === 'file') return typeof value['name'] === 'string'
  if (value['type'] !== 'image') return false
  return (
    typeof value['source'] === 'string' &&
    (value['source'].startsWith('/api/images/') ||
      /^data:image\/(png|jpeg|gif|webp);base64,[A-Za-z0-9+/]+={0,2}$/.test(
        value['source'],
      )) &&
    typeof value['available'] === 'boolean'
  )
}

function isRestPeriod(value: Record<string, unknown>): boolean {
  if (typeof value['since'] !== 'string') return false
  switch (value['state']) {
    case 'resting':
      return typeof value['until'] === 'string'
    case 'completed':
    case 'interrupted':
      return typeof value['endedAt'] === 'string'
    default:
      return value['state'] === 'cut_off'
  }
}

function isToolGroupItem(value: unknown): value is ToolGroupItem {
  if (!isRecord(value) || typeof value['type'] !== 'string') return false
  if (value['type'] === 'rest') return isRestPeriod(value)
  if (value['type'] === 'thinking') {
    return (
      typeof value['text'] === 'string' &&
      (value['thinkingDurationMs'] === undefined ||
        (typeof value['thinkingDurationMs'] === 'number' &&
          Number.isInteger(value['thinkingDurationMs']) &&
          value['thinkingDurationMs'] >= 0))
    )
  }
  return (
    value['type'] === 'tool_use' &&
    typeof value['tool'] === 'string' &&
    (value['target'] === undefined || typeof value['target'] === 'string') &&
    typeof value['failed'] === 'boolean' &&
    (value['failure'] === undefined || isToolFailure(value['failure']))
  )
}

function isToolFailure(value: unknown): value is ToolFailure {
  if (
    !isRecord(value) ||
    (value['type'] !== 'failed' && value['type'] !== 'denied') ||
    typeof value['title'] !== 'string' ||
    (value['reason'] !== undefined && typeof value['reason'] !== 'string')
  ) {
    return false
  }
  return value['type'] === 'denied'
    ? value['output'] === undefined
    : value['output'] === undefined || typeof value['output'] === 'string'
}

function hasValidOptionalToolGroupItems(
  value: Record<string, unknown>,
): boolean {
  return (
    value['items'] === undefined ||
    (Array.isArray(value['items']) && value['items'].every(isToolGroupItem))
  )
}

function isProposalOption(value: unknown): boolean {
  return (
    isRecord(value) &&
    typeof value['label'] === 'string' &&
    (value['description'] === null ||
      typeof value['description'] === 'string') &&
    Array.isArray(value['pros']) &&
    value['pros'].every((pro) => typeof pro === 'string') &&
    Array.isArray(value['cons']) &&
    value['cons'].every((con) => typeof con === 'string') &&
    typeof value['recommended'] === 'boolean'
  )
}

function isProposalAnswer(value: unknown): boolean {
  return (
    isRecord(value) &&
    (value['choice'] === null ||
      (typeof value['choice'] === 'number' &&
        Number.isInteger(value['choice']) &&
        value['choice'] >= 0)) &&
    (value['comment'] === null || typeof value['comment'] === 'string')
  )
}

function isChatItem(value: unknown): value is ChatItem {
  if (!isRecord(value) || typeof value['type'] !== 'string') return false
  switch (value['type']) {
    case 'assistant':
      return (
        hasValidOptionalId(value) &&
        hasValidOptionalTimestamp(value) &&
        typeof value['text'] === 'string'
      )
    case 'narration':
    case 'thinking':
      return (
        hasValidOptionalTimestamp(value) &&
        typeof value['text'] === 'string' &&
        (value['thinkingDurationMs'] === undefined ||
          (typeof value['thinkingDurationMs'] === 'number' &&
            Number.isInteger(value['thinkingDurationMs']) &&
            value['thinkingDurationMs'] >= 0))
      )
    case 'user':
      return (
        typeof value['text'] === 'string' &&
        hasValidOptionalId(value) &&
        (value['rewindId'] === undefined ||
          typeof value['rewindId'] === 'string') &&
        (value['queuedPromptId'] === undefined ||
          typeof value['queuedPromptId'] === 'string') &&
        hasValidOptionalProposalAnswer(value) &&
        hasValidOptionalTimestamp(value)
      )
    case 'queued_user':
    case 'user_with_content':
      return (
        Array.isArray(value['content']) &&
        value['content'].every(isUserContentPart) &&
        (value['type'] !== 'user_with_content' || hasValidOptionalId(value)) &&
        (value['type'] !== 'queued_user' ||
          value['undelivered'] === undefined ||
          typeof value['undelivered'] === 'boolean') &&
        (value['type'] !== 'queued_user' ||
          value['whenIdle'] === undefined ||
          typeof value['whenIdle'] === 'boolean') &&
        (value['type'] !== 'queued_user' ||
          value['turnFailed'] === undefined ||
          typeof value['turnFailed'] === 'boolean') &&
        (value['type'] !== 'user_with_content' ||
          value['rewindId'] === undefined ||
          typeof value['rewindId'] === 'string') &&
        (value['queuedPromptId'] === undefined ||
          typeof value['queuedPromptId'] === 'string') &&
        (value['from'] === undefined || typeof value['from'] === 'string') &&
        hasValidOptionalTimestamp(value)
      )
    case 'peer':
      return (
        (value['direction'] === 'from' || value['direction'] === 'to') &&
        typeof value['session_id'] === 'string' &&
        (value['session_title'] === undefined ||
          typeof value['session_title'] === 'string') &&
        Array.isArray(value['content']) &&
        value['content'].every(isUserContentPart) &&
        hasValidOptionalTimestamp(value)
      )
    case 'subagent_report':
      return (
        typeof value['agent_id'] === 'string' &&
        typeof value['agent_name'] === 'string' &&
        (value['description'] === undefined ||
          typeof value['description'] === 'string') &&
        typeof value['text'] === 'string' &&
        hasValidOptionalTimestamp(value)
      )
    case 'event':
      return (
        (value['kind'] === 'armyknife' ||
          value['kind'] === 'compact_boundary' ||
          value['kind'] === 'system' ||
          value['kind'] === 'hook') &&
        typeof value['text'] === 'string' &&
        typeof value['failed'] === 'boolean' &&
        hasValidOptionalTimestamp(value) &&
        (value['untilDoneResult'] === undefined ||
          isUntilDoneResult(value['untilDoneResult'])) &&
        hasValidOptionalUntilDoneTargets(value) &&
        hasValidOptionalTodoResolution(value) &&
        hasValidOptionalFileNames(value)
      )
    case 'file_attachment':
      return (
        Array.isArray(value['files']) &&
        value['files'].every(
          (file) =>
            isRecord(file) &&
            typeof file['name'] === 'string' &&
            typeof file['source'] === 'string' &&
            typeof file['size'] === 'number' &&
            Number.isSafeInteger(file['size']) &&
            file['size'] >= 0 &&
            typeof file['isImage'] === 'boolean' &&
            (file['previewType'] === 'image' ||
              file['previewType'] === 'markdown' ||
              file['previewType'] === 'text' ||
              file['previewType'] === 'video' ||
              file['previewType'] === 'audio' ||
              file['previewType'] === 'pdf' ||
              file['previewType'] === 'html' ||
              file['previewType'] === 'download') &&
            typeof file['available'] === 'boolean',
        ) &&
        (value['caption'] === null || typeof value['caption'] === 'string') &&
        hasValidOptionalTimestamp(value)
      )
    case 'todo':
      return (
        typeof value['seq'] === 'number' &&
        typeof value['title'] === 'string' &&
        (value['detail'] === null || typeof value['detail'] === 'string') &&
        typeof value['completed'] === 'boolean' &&
        value['completed'] === (value['resolution'] !== null) &&
        (value['resolution'] === null ||
          value['resolution'] === 'completed' ||
          value['resolution'] === 'rejected' ||
          value['resolution'] === 'withdrawn') &&
        (value['comment'] === null || typeof value['comment'] === 'string') &&
        hasValidOptionalSessionEndedAt(value)
      )
    case 'tool_summary':
      return (
        typeof value['summary'] === 'string' &&
        hasValidOptionalTimestamp(value) &&
        hasValidOptionalToolGroupItems(value) &&
        (value['operations'] === undefined ||
          (Array.isArray(value['operations']) &&
            value['operations'].every(
              (operation) =>
                isRecord(operation) &&
                typeof operation['tool'] === 'string' &&
                (operation['target'] === undefined ||
                  typeof operation['target'] === 'string') &&
                (operation['failed'] === undefined ||
                  typeof operation['failed'] === 'boolean') &&
                (operation['failure'] === undefined ||
                  isToolFailure(operation['failure'])),
            )))
      )
    case 'tool_in_progress':
      return (
        typeof value['tool'] === 'string' &&
        (value['target'] === undefined ||
          typeof value['target'] === 'string') &&
        hasValidOptionalToolGroupItems(value) &&
        (value['rest'] === undefined ||
          (isRecord(value['rest']) &&
            typeof value['rest']['since'] === 'string' &&
            typeof value['rest']['until'] === 'string'))
      )
    case 'question':
      return (
        (value['requestId'] === undefined ||
          typeof value['requestId'] === 'string') &&
        (value['cancelled'] === undefined ||
          typeof value['cancelled'] === 'boolean') &&
        hasValidOptionalTimestamp(value) &&
        Array.isArray(value['questions']) &&
        value['questions'].length > 0 &&
        value['questions'].every(
          (question) =>
            isRecord(question) &&
            typeof question['question'] === 'string' &&
            (question['header'] === undefined ||
              typeof question['header'] === 'string') &&
            Array.isArray(question['choices']) &&
            question['choices'].every(
              (choice) =>
                isRecord(choice) &&
                typeof choice['label'] === 'string' &&
                (choice['description'] === undefined ||
                  typeof choice['description'] === 'string'),
            ) &&
            typeof question['multi_select'] === 'boolean' &&
            (question['answer'] === null ||
              typeof question['answer'] === 'string'),
        )
      )
    case 'proposal':
      return (
        typeof value['seq'] === 'number' &&
        Number.isInteger(value['seq']) &&
        value['seq'] > 0 &&
        typeof value['title'] === 'string' &&
        (value['summary'] === null || typeof value['summary'] === 'string') &&
        Array.isArray(value['options']) &&
        value['options'].every(isProposalOption) &&
        (value['answer'] === null || isProposalAnswer(value['answer'])) &&
        typeof value['resolved'] === 'boolean' &&
        hasValidOptionalSessionEndedAt(value)
      )
    case 'todo':
      return (
        typeof value['seq'] === 'number' &&
        Number.isInteger(value['seq']) &&
        value['seq'] > 0 &&
        typeof value['title'] === 'string' &&
        (value['detail'] === null || typeof value['detail'] === 'string') &&
        typeof value['completed'] === 'boolean' &&
        (value['comment'] === null || typeof value['comment'] === 'string')
      )
    case 'permission':
      return (
        (value['requestId'] === undefined ||
          typeof value['requestId'] === 'string') &&
        typeof value['tool'] === 'string' &&
        typeof value['description'] === 'string' &&
        hasValidOptionalToolGroupItems(value)
      )
    case 'permission_denied':
      return (
        typeof value['seq'] === 'number' &&
        Number.isInteger(value['seq']) &&
        value['seq'] > 0 &&
        (value['toolUseId'] === undefined ||
          typeof value['toolUseId'] === 'string') &&
        typeof value['tool'] === 'string' &&
        typeof value['inputSummary'] === 'string' &&
        (value['reason'] === null || typeof value['reason'] === 'string') &&
        typeof value['retryable'] === 'boolean' &&
        typeof value['resolved'] === 'boolean' &&
        (value['resolution'] === null ||
          value['resolution'] === 'approved' ||
          value['resolution'] === 'dismissed')
      )
    default:
      return false
  }
}

function isMessageImageSources(
  value: unknown,
): value is Record<string, Record<string, string | null>> {
  return (
    isRecord(value) &&
    Object.values(value).every(
      (sources) =>
        isRecord(sources) &&
        Object.values(sources).every(
          (source) => source === null || typeof source === 'string',
        ),
    )
  )
}

function isBackgroundTask(value: unknown): value is BackgroundTask {
  return (
    isRecord(value) &&
    typeof value['id'] === 'string' &&
    typeof value['description'] === 'string' &&
    typeof value['elapsedSeconds'] === 'number' &&
    (value['kind'] === 'subagent' || value['kind'] === 'background_task') &&
    (value['agentType'] === undefined || typeof value['agentType'] === 'string')
  )
}

function isSkillSuggestion(value: unknown): value is SkillSuggestion {
  return (
    isRecord(value) &&
    typeof value['name'] === 'string' &&
    typeof value['description'] === 'string'
  )
}

function isPendingCard(value: unknown): value is PendingCard {
  return (
    isRecord(value) &&
    typeof value['sessionId'] === 'string' &&
    typeof value['sessionTitle'] === 'string' &&
    (value['own'] === undefined || typeof value['own'] === 'boolean') &&
    isChatItem(value['item']) &&
    (value['item'].type === 'proposal' || value['item'].type === 'todo') &&
    typeof value['item'].createdAt === 'string' &&
    Number.isFinite(Date.parse(value['item'].createdAt)) &&
    (value['imageSources'] === undefined ||
      (isRecord(value['imageSources']) &&
        Object.values(value['imageSources']).every(
          (source) => source === null || typeof source === 'string',
        )))
  )
}

export function isConversationResponse(
  value: unknown,
): value is ConversationResponse {
  const hasStableDigest =
    isRecord(value) &&
    value['stableStart'] !== undefined &&
    value['stableEnd'] !== undefined &&
    value['stableDigest'] !== undefined
  return (
    isRecord(value) &&
    Array.isArray(value['messages']) &&
    value['messages'].every(isChatItem) &&
    hasValidOptionalSettledPermissions(value) &&
    (value['pendingDescendantCards'] === undefined ||
      (Array.isArray(value['pendingDescendantCards']) &&
        value['pendingDescendantCards'].every(isPendingCard))) &&
    (value['messageImageSources'] === undefined ||
      isMessageImageSources(value['messageImageSources'])) &&
    (value['confirmedQueuedPromptIds'] === undefined ||
      (Array.isArray(value['confirmedQueuedPromptIds']) &&
        value['confirmedQueuedPromptIds'].every(
          (messageId) => typeof messageId === 'string',
        ))) &&
    Array.isArray(value['backgroundTasks']) &&
    value['backgroundTasks'].every(isBackgroundTask) &&
    (value['vibeMode'] === undefined || isVibeMode(value['vibeMode'])) &&
    (value['skills'] === undefined ||
      (Array.isArray(value['skills']) &&
        value['skills'].every(isSkillSuggestion))) &&
    (value['epoch'] === undefined || typeof value['epoch'] === 'string') &&
    (value['olderCursor'] === undefined ||
      typeof value['olderCursor'] === 'string') &&
    (value['newerCount'] === undefined ||
      (typeof value['newerCount'] === 'number' &&
        Number.isInteger(value['newerCount']) &&
        value['newerCount'] >= 0)) &&
    (value['epochReset'] === undefined ||
      typeof value['epochReset'] === 'boolean') &&
    typeof value['start'] === 'number' &&
    Number.isInteger(value['start']) &&
    value['start'] >= 0 &&
    typeof value['total'] === 'number' &&
    Number.isInteger(value['total']) &&
    value['total'] >= value['start'] + value['messages'].length &&
    ((value['stableStart'] === undefined &&
      value['stableEnd'] === undefined &&
      value['stableDigest'] === undefined) ||
      (hasStableDigest &&
        typeof value['stableStart'] === 'number' &&
        Number.isInteger(value['stableStart']) &&
        value['stableStart'] >= 0 &&
        value['stableStart'] <= value['total'] &&
        typeof value['stableEnd'] === 'number' &&
        Number.isInteger(value['stableEnd']) &&
        value['stableEnd'] >= value['stableStart'] &&
        value['stableEnd'] <= value['total'] &&
        typeof value['stableDigest'] === 'string')) &&
    typeof value['hasUnansweredProposal'] === 'boolean' &&
    (value['activeQuestionIndex'] === null ||
      (typeof value['activeQuestionIndex'] === 'number' &&
        Number.isInteger(value['activeQuestionIndex']) &&
        value['activeQuestionIndex'] >= 0 &&
        value['activeQuestionIndex'] < value['total']))
  )
}

export function isSessionActions(value: unknown): value is SessionActions {
  return (
    isRecord(value) &&
    typeof value['message'] === 'boolean' &&
    typeof value['answerQuestion'] === 'boolean' &&
    (value['startup'] === undefined ||
      value['startup'] === 'pending' ||
      value['startup'] === 'stuck') &&
    (value['startupAt'] === undefined ||
      typeof value['startupAt'] === 'string') &&
    (value['restart'] === undefined || typeof value['restart'] === 'boolean') &&
    typeof value['interrupt'] === 'boolean' &&
    typeof value['openInTerminal'] === 'boolean' &&
    typeof value['rewind'] === 'boolean' &&
    (value['permission'] === undefined ||
      (isRecord(value['permission']) &&
        typeof value['permission']['approve'] === 'boolean' &&
        typeof value['permission']['reject'] === 'boolean'))
  )
}

export function isRewindResponse(
  value: unknown,
): value is { sessionId: string } {
  return isRecord(value) && typeof value['sessionId'] === 'string'
}

export type ReviewDocumentResponse = {
  id: string
  revision: string
  frontmatter: JsonValue
  body: string
  relatedIssueTitles?: Record<string, string>
}

function isStringRecord(value: unknown): value is Record<string, string> {
  return (
    isRecord(value) &&
    !Array.isArray(value) &&
    Object.values(value).every((item) => typeof item === 'string')
  )
}

export function isReviewDocumentResponse(
  value: unknown,
): value is ReviewDocumentResponse {
  return (
    isRecord(value) &&
    typeof value['id'] === 'string' &&
    typeof value['revision'] === 'string' &&
    isJsonValue(value['frontmatter']) &&
    typeof value['body'] === 'string' &&
    (value['relatedIssueTitles'] === undefined ||
      isStringRecord(value['relatedIssueTitles']))
  )
}
