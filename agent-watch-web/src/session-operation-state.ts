import type { SessionOperation } from '#session-operation-types'
import type {
  ChatItem,
  ConversationResponse,
  PendingCard,
  Session,
  SessionActions,
} from '#types'

type PendingCardOperation = Extract<
  SessionOperation,
  { type: 'proposal_answer' | 'todo_resolve' | 'todo_fold' }
>
type PendingCardResolutionOperation = Extract<
  SessionOperation,
  { type: 'proposal_answer' | 'todo_resolve' }
>

function isPendingCardForOperation(
  card: PendingCard,
  operation: PendingCardOperation,
) {
  return (
    card.sessionId === operation.sessionId &&
    card.item.type ===
      (operation.type === 'proposal_answer' ? 'proposal' : 'todo') &&
    card.item.seq === operation.seq
  )
}

function isPendingMessageForOperation(
  message: ChatItem,
  operation: PendingCardResolutionOperation,
) {
  if (operation.type === 'proposal_answer') {
    return (
      message.type === 'proposal' &&
      message.seq === operation.seq &&
      !message.resolved
    )
  }
  return (
    message.type === 'todo' &&
    message.seq === operation.seq &&
    !message.completed
  )
}

function hasPendingCardForOperation(
  conversation: ConversationResponse,
  operation: PendingCardResolutionOperation,
) {
  // Empty pending-card lists are omitted from the messages response.
  return (
    conversation.messages.some((message) =>
      isPendingMessageForOperation(message, operation),
    ) ||
    conversation.pendingDescendantCards?.some((card) =>
      isPendingCardForOperation(card, operation),
    ) === true
  )
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function applySessionOperation(
  sessions: readonly Session[],
  operation: SessionOperation,
): Session[] {
  if (operation.type === 'close') {
    return sessions.filter((session) => session.id !== operation.sessionId)
  }
  return sessions.map((session) => {
    if (session.id !== operation.sessionId) return session
    switch (operation.type) {
      case 'today':
        return { ...session, isToday: operation.isToday }
      case 'later':
        return {
          ...session,
          categoryWhenNotLater:
            session.category === 'later'
              ? (session.categoryWhenNotLater ?? 'needs_action')
              : session.category,
          category: 'later',
          laterUntil: operation.expectedDeadline,
        }
      case 'later_until_done':
        return {
          ...session,
          categoryWhenNotLater:
            session.category === 'later'
              ? (session.categoryWhenNotLater ?? 'needs_action')
              : session.category,
          category: 'later',
          laterUntil: null,
        }
      case 'back_now': {
        if (
          session.category !== 'later' &&
          (session.laterUntil === null || session.laterUntil === undefined) &&
          session.categoryWhenNotLater === undefined
        ) {
          return session
        }
        const next = { ...session }
        delete next.categoryWhenNotLater
        return {
          ...next,
          category: session.categoryWhenNotLater ?? 'needs_action',
          laterUntil: null,
        }
      }
      case 'primary_task': {
        const task = session.tasks?.find(({ id }) => id === operation.taskId)
        return task === undefined ? session : { ...session, task }
      }
      case 'title':
        return operation.title.trim() === ''
          ? session
          : { ...session, title: operation.title.trim() }
      default:
        return session
    }
  })
}

function updateChatItems(
  messages: ChatItem[],
  update: (message: ChatItem) => ChatItem | null,
) {
  return messages.flatMap((message) => {
    const next = update(message)
    return next === null ? [] : [next]
  })
}

export function applyConversationOperation(
  conversation: ConversationResponse,
  operation: SessionOperation,
  conversationSessionId?: string,
): ConversationResponse {
  let messages = conversation.messages
  let total = conversation.total
  let pendingDescendantCards = conversation.pendingDescendantCards
  const ownsOperation =
    conversationSessionId === undefined ||
    operation.sessionId === conversationSessionId
  switch (operation.type) {
    case 'message': {
      const messageCountBefore = operation.messageCountBefore
      const hasServerMessage = conversation.messages.some((message, index) =>
        isServerMessageForOperation(
          message,
          index,
          conversation,
          operation,
          messageCountBefore,
        ),
      )
      if (!hasServerMessage) {
        const content = []
        if (operation.content !== '') {
          content.push({ type: 'text' as const, text: operation.content })
        }
        for (const attachment of operation.attachments ?? []) {
          if (!isRecord(attachment)) continue
          const name = attachment['name']
          const mimeType = attachment['mimeType']
          const data = attachment['data']
          if (typeof name !== 'string') continue
          if (
            typeof mimeType === 'string' &&
            ['image/png', 'image/jpeg', 'image/gif', 'image/webp'].includes(
              mimeType,
            ) &&
            typeof data === 'string'
          ) {
            content.push({
              type: 'image' as const,
              source: `data:${mimeType};base64,${data}`,
              available: true,
            })
          } else {
            content.push({ type: 'file' as const, name })
          }
        }
        messages = [...messages, { type: 'queued_user', content }]
        total += 1
      }
      break
    }
    case 'answer':
      messages = updateChatItems(messages, (message) => {
        if (
          message.type !== 'question' ||
          message.requestId !== operation.requestId
        ) {
          return message
        }
        if (operation.skip === true) return null
        return {
          ...message,
          questions: message.questions.map((question) => ({
            ...question,
            answer: operation.answers?.[question.question] ?? question.answer,
          })),
        }
      })
      break
    case 'proposal_answer':
      if (!ownsOperation) {
        pendingDescendantCards = pendingDescendantCards?.filter(
          (card) => !isPendingCardForOperation(card, operation),
        )
      }
      break
    case 'todo_resolve':
      if (!ownsOperation) {
        pendingDescendantCards = pendingDescendantCards?.filter(
          (card) => !isPendingCardForOperation(card, operation),
        )
      }
      break
    case 'todo_fold':
      if (ownsOperation) {
        messages = updateChatItems(messages, (message) =>
          message.type === 'todo' && message.seq === operation.seq
            ? { ...message, folded: operation.folded }
            : message,
        )
      }
      pendingDescendantCards = pendingDescendantCards?.map((card) =>
        card.sessionId === operation.sessionId &&
        card.item.type === 'todo' &&
        card.item.seq === operation.seq
          ? { ...card, item: { ...card.item, folded: operation.folded } }
          : card,
      )
      break
    case 'permission_retry':
      messages = updateChatItems(messages, (message) =>
        message.type === 'permission_denied' && message.seq === operation.seq
          ? { ...message, resolved: true, resolution: 'approved' }
          : message,
      )
      break
    case 'permission_dismiss':
      messages = updateChatItems(messages, (message) =>
        message.type === 'permission_denied' && message.seq === operation.seq
          ? { ...message, resolved: true, resolution: 'dismissed' }
          : message,
      )
      break
    default:
      break
  }
  return {
    ...conversation,
    messages,
    total,
    ...(pendingDescendantCards === undefined ? {} : { pendingDescendantCards }),
    hasUnansweredProposal: messages.some(
      (message) =>
        message.type === 'proposal' &&
        message.answer === null &&
        !message.resolved,
    ),
    activeQuestionIndex: (() => {
      const index = messages.findLastIndex(
        (message) => message.type === 'question',
      )
      return index < 0 ? null : conversation.start + index
    })(),
  }
}

export function isConversationOperationConfirmed(
  conversation: ConversationResponse,
  operation: SessionOperation,
  actions: SessionActions | null,
  conversationSessionId?: string,
) {
  if (
    conversationSessionId !== undefined &&
    operation.sessionId !== conversationSessionId &&
    (operation.type === 'proposal_answer' ||
      operation.type === 'todo_resolve' ||
      operation.type === 'todo_fold')
  ) {
    const card = conversation.pendingDescendantCards?.find((pendingCard) =>
      isPendingCardForOperation(pendingCard, operation),
    )
    if (
      operation.type === 'proposal_answer' ||
      operation.type === 'todo_resolve'
    ) {
      return card === undefined
    }
    return (
      card?.item.type === 'todo' &&
      (card.item.folded ?? false) === operation.folded
    )
  }
  switch (operation.type) {
    case 'message':
      return (
        (operation.queuedPromptId !== undefined &&
          conversation.confirmedQueuedPromptIds?.includes(
            operation.queuedPromptId,
          ) === true) ||
        conversation.messages.some((message, index) =>
          isServerMessageForOperation(
            message,
            index,
            conversation,
            operation,
            operation.messageCountBefore,
          ),
        )
      )
    case 'answer': {
      const question = conversation.messages.find(
        (message) =>
          message.type === 'question' &&
          message.requestId === operation.requestId,
      )
      if (operation.skip === true) return question === undefined
      return (
        question === undefined ||
        (question.type === 'question' &&
          question.questions.every(
            (item) => item.answer === operation.answers?.[item.question],
          ))
      )
    }
    case 'proposal_answer':
      return (
        conversation.messages.some(
          (message) =>
            message.type === 'proposal' &&
            message.seq === operation.seq &&
            message.answer?.choice === operation.choice &&
            message.answer.comment === operation.comment &&
            message.resolved,
        ) || !hasPendingCardForOperation(conversation, operation)
      )
    case 'todo_resolve':
      return (
        conversation.messages.some(
          (message) =>
            message.type === 'todo' &&
            message.seq === operation.seq &&
            message.completed &&
            message.resolution === operation.resolution &&
            message.comment === operation.comment,
        ) || !hasPendingCardForOperation(conversation, operation)
      )
    case 'todo_fold':
      return conversation.messages.some(
        (message) =>
          message.type === 'todo' &&
          message.seq === operation.seq &&
          (message.folded ?? false) === operation.folded,
      )
    case 'permission':
      return (
        (actions !== null &&
          !conversation.messages.some(
            (message) =>
              message.type === 'permission' &&
              message.requestId === operation.requestId,
          )) ||
        (operation.action === 'approve'
          ? actions?.permission?.approve !== true
          : actions?.permission?.reject !== true)
      )
    case 'permission_retry':
    case 'permission_dismiss':
      return conversation.messages.some(
        (message) =>
          message.type === 'permission_denied' &&
          message.seq === operation.seq &&
          message.resolved,
      )
    default:
      return false
  }
}

function matchesUserMessage(
  message: ChatItem,
  operation: Extract<SessionOperation, { type: 'message' }>,
) {
  const expectedAttachmentCount = operation.attachments?.length ?? 0
  if (message.type === 'user') {
    return expectedAttachmentCount === 0 && message.text === operation.content
  }
  if (message.type !== 'queued_user' && message.type !== 'user_with_content') {
    return false
  }
  const text = message.content
    .filter((part) => part.type === 'text')
    .map((part) => part.text)
    .join('')
  const actualAttachmentCount = message.content.filter(
    (part) => part.type === 'image' || part.type === 'file',
  ).length
  return (
    text === operation.content &&
    actualAttachmentCount === expectedAttachmentCount
  )
}

function isServerMessageForOperation(
  message: ChatItem,
  index: number,
  conversation: ConversationResponse,
  operation: Extract<SessionOperation, { type: 'message' }>,
  messageCountBefore: number | undefined,
) {
  if (operation.queuedPromptId !== undefined) {
    return (
      (message.type === 'user' ||
        message.type === 'queued_user' ||
        message.type === 'user_with_content') &&
      message.queuedPromptId === operation.queuedPromptId
    )
  }
  if (!matchesUserMessage(message, operation)) return false
  return (
    messageCountBefore === undefined ||
    conversation.start + index >= messageCountBefore
  )
}

export function isSessionOperationConfirmed(
  operation: SessionOperation,
  sessions: readonly Session[],
) {
  const session = sessions.find(({ id }) => id === operation.sessionId)
  switch (operation.type) {
    case 'today':
      return (session?.isToday ?? false) === operation.isToday
    case 'later':
      return (
        session?.category === 'later' &&
        (session.laterUntil ?? null) === operation.expectedDeadline
      )
    case 'later_until_done':
      return (
        session?.category === 'later' && (session.laterUntil ?? null) === null
      )
    case 'back_now':
      return session !== undefined && session.category !== 'later'
    case 'close':
      return session === undefined
    case 'primary_task':
      return session?.task?.id === operation.taskId
    case 'title':
      return operation.title.trim() === ''
        ? false
        : session?.title === operation.title.trim()
    default:
      return true
  }
}

export function isSessionListOperation(operation: SessionOperation) {
  return (
    operation.type === 'today' ||
    operation.type === 'later' ||
    operation.type === 'later_until_done' ||
    operation.type === 'back_now' ||
    operation.type === 'close' ||
    operation.type === 'primary_task' ||
    operation.type === 'title'
  )
}

export function requiresStateConfirmation(operation: SessionOperation) {
  if (operation.type === 'rewind') return false
  if (operation.type === 'title' && operation.title.trim() === '') return false
  return (
    isSessionListOperation(operation) ||
    operation.type === 'message' ||
    operation.type === 'answer' ||
    operation.type === 'proposal_answer' ||
    operation.type === 'todo_resolve' ||
    operation.type === 'todo_fold' ||
    operation.type === 'permission' ||
    operation.type === 'permission_retry' ||
    operation.type === 'permission_dismiss'
  )
}
