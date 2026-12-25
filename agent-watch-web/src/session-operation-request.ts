import type { SessionOperation } from '#session-operation-types'

export function requestFor(operation: SessionOperation) {
  switch (operation.type) {
    case 'today':
      return { path: 'today', body: { isToday: operation.isToday } }
    case 'later':
      return {
        path: 'later',
        body: {
          preset: operation.preset,
          expectedDeadline: operation.expectedDeadline,
        },
      }
    case 'later_until_done':
      return {
        path: 'later',
        body: { preset: 'until_done', targets: operation.targets },
      }
    case 'back_now':
      return { path: 'later', body: { preset: 'back_now' } }
    case 'close':
      return {
        path: 'close',
        body: {
          keepWorktree: operation.keepWorktree,
          ...(operation.stopAndClose === true ? { stopAndClose: true } : {}),
          ...(operation.closeChildren === undefined
            ? {}
            : { closeChildren: operation.closeChildren }),
          ...(operation.discard === undefined
            ? {}
            : { discard: operation.discard }),
        },
      }
    case 'focus':
      return { path: 'focus', body: undefined }
    case 'resume':
      return { path: 'resume', body: undefined }
    case 'restart':
      return {
        path: 'restart',
        body:
          operation.mode === undefined || operation.mode === 'immediate'
            ? undefined
            : { mode: operation.mode },
      }
    case 'restart_cancel':
      return { path: 'restart/cancel', body: undefined }
    case 'resume_retry':
      return { path: 'resume/retry', body: undefined }
    case 'interrupt':
      return { path: 'interrupt', body: undefined }
    case 'vibe':
      return { path: 'vibe', body: { enabled: operation.enabled } }
    case 'title':
      return { path: 'title', body: { title: operation.title } }
    case 'message':
      return {
        path: 'messages',
        body: {
          content: operation.content,
          ...(operation.queuedPromptId === undefined
            ? {}
            : { messageId: operation.queuedPromptId }),
          ...(operation.attachments === undefined
            ? {}
            : { attachments: operation.attachments }),
          ...(operation.whenIdle === true ? { whenIdle: true } : {}),
        },
      }
    case 'command_preview':
    case 'command_execute':
      return {
        path:
          operation.type === 'command_preview'
            ? 'commands/preview'
            : 'commands/execute',
        body: {
          messageText: operation.messageText,
          commands: operation.commands,
          ...(operation.todo === undefined ? {} : { todo: operation.todo }),
        },
      }
    case 'answer':
      return {
        path: 'answer',
        body: {
          requestId: operation.requestId,
          ...(operation.skip === true
            ? { skip: true }
            : { answers: operation.answers }),
        },
      }
    case 'proposal_answer':
      return {
        path: `proposals/${String(operation.seq)}/answer`,
        body: {
          choice: operation.choice,
          comment: operation.comment,
          ...(operation.expectedBody === undefined
            ? {}
            : { expectedBody: operation.expectedBody }),
          ...(operation.attachments === undefined
            ? {}
            : { attachments: operation.attachments }),
        },
      }
    case 'todo_resolve':
      return {
        path: `todos/${String(operation.seq)}/resolve`,
        body: {
          resolution: operation.resolution,
          comment: operation.comment,
          ...(operation.expectedTitle === undefined
            ? {}
            : {
                expectedTitle: operation.expectedTitle,
                expectedDetail: operation.expectedDetail,
              }),
          ...(operation.attachments === undefined
            ? {}
            : { attachments: operation.attachments }),
        },
      }
    case 'permission':
      return {
        path: `permission/${operation.action}`,
        body: { requestId: operation.requestId },
      }
    case 'permission_retry':
      return {
        path: `permission-denials/${String(operation.seq)}/retry`,
        body: undefined,
      }
    case 'permission_dismiss':
      return {
        path: `permission-denials/${String(operation.seq)}/dismiss`,
        body: undefined,
      }
    case 'primary_task':
      return { path: 'primary-task', body: { taskId: operation.taskId } }
    case 'merge':
      return {
        path: `pull-requests/${String(operation.number)}/merge`,
        body: {
          owner: operation.owner,
          repo: operation.repo,
          expectedHeadSha: operation.expectedHeadSha,
        },
      }
    case 'rewind':
      return {
        path: 'rewind',
        body: { messageId: operation.messageId, mode: operation.mode },
      }
    case 'review_document_save':
    case 'review_document_finish':
      return {
        path: `review-document/${operation.type === 'review_document_save' ? 'save' : 'finish'}`,
        body: {
          id: operation.id,
          revision: operation.revision,
          frontmatter: operation.frontmatter,
          body: operation.body,
          ...(operation.discardUnresponsiveEditor === true
            ? { discardUnresponsiveEditor: true }
            : {}),
        },
      }
    case 'review_document_action':
      return {
        path: 'review-document/action',
        body: {
          id: operation.id,
          revision: operation.revision,
          frontmatter: operation.frontmatter,
          body: operation.body,
          action: operation.action,
          ...(operation.expectedPullRequestTarget === undefined
            ? {}
            : {
                expectedPullRequestTarget: operation.expectedPullRequestTarget,
              }),
          ...(operation.discardUnresponsiveEditor === true
            ? { discardUnresponsiveEditor: true }
            : {}),
        },
      }
  }
}
