import {
  type AsyncAction,
  isAsyncActionFailureStatus,
} from '#async-action-model'
import { refusedActionTitle } from '#components/review-document-action-label'

export function copyAsyncAction(action: AsyncAction) {
  const pr =
    action.pullRequestNumber === undefined
      ? ''
      : `PR #${String(action.pullRequestNumber)}`
  const labels: { title: string; line?: string } = (() => {
    switch (action.status) {
      case 'reviewDocumentActionRunning':
        return {
          title: `${action.reviewDocumentAction ?? 'Review action'} in progress`,
          line: `${action.reviewDocumentAction ?? 'Review action'} in progress`,
        }
      case 'reviewDocumentActionSucceeded':
        // The link to the result follows these words.
        if (action.result !== undefined) {
          return { title: action.result.did, line: action.result.did }
        }
        return {
          title: `${action.reviewDocumentAction ?? 'Review action'} completed`,
          line: `${action.reviewDocumentAction ?? 'Review action'} completed`,
        }
      case 'reviewDocumentActionFailed':
        return {
          title: `${action.reviewDocumentAction ?? 'Review action'} failed`,
          line: `${action.reviewDocumentAction ?? 'Review action'} failed`,
        }
      case 'prConflict':
      case 'draftConflict':
        return action.kind === 'review_document'
          ? reviewDocumentConflictCopy(action.reviewDocumentAction)
          : { title: '', line: '' }
      case 'editorUnsaved':
      case 'editorUnresponsive': {
        if (action.reviewDocumentAction === undefined) {
          return { title: '', line: '' }
        }
        const reason =
          action.status === 'editorUnsaved'
            ? 'editor has unsaved input'
            : 'editor is not responding'
        const title = `${refusedActionTitle(action.reviewDocumentAction)} · ${reason}`
        return { title, line: title }
      }
      case 'merging':
        return action.kind === 'merge'
          ? { title: `Merging ${pr}`, line: `Merging ${pr}…` }
          : { title: '', line: '' }
      case 'merged':
        return action.kind === 'merge'
          ? { title: `Merged ${pr}`, line: `Merged ${pr}` }
          : { title: '', line: '' }
      case 'alreadyMerged':
        return action.kind === 'merge'
          ? {
              title: `${pr} was already merged`,
              line: `${pr} was already merged`,
            }
          : { title: '', line: '' }
      case 'queued':
        return action.kind === 'merge'
          ? {
              title: `Added ${pr} to the merge queue`,
              line: `Added ${pr} to the merge queue`,
            }
          : { title: '', line: '' }
      case 'mergeFailed':
        return action.kind === 'merge'
          ? { title: `Merge failed · ${pr}`, line: `Merge of ${pr} failed` }
          : { title: '', line: '' }
      case 'closing':
        return action.kind === 'close'
          ? { title: 'Closing session', line: 'Closing session…' }
          : { title: '', line: '' }
      case 'closed':
        if (action.kind === 'discard') {
          return {
            title: 'Closed session and deleted worktree',
            line: 'Closed session and deleted worktree',
          }
        }
        return action.kind === 'close'
          ? { title: 'Closed session', line: 'Closed session' }
          : { title: '', line: '' }
      case 'closeFailed':
        return action.kind === 'close'
          ? { title: 'Close failed', line: 'Close failed' }
          : { title: '', line: '' }
      case 'deleting':
        return action.kind === 'discard'
          ? { title: 'Deleting worktree', line: 'Deleting worktree…' }
          : { title: '', line: '' }
      case 'deleteChanged':
      case 'deleteBlocked':
        return action.kind === 'discard'
          ? {
              title: 'Did not delete worktree',
              line: 'Did not delete worktree',
            }
          : { title: '', line: '' }
      case 'deleteFailed':
        return action.kind === 'discard'
          ? { title: 'Delete failed', line: 'Delete failed' }
          : { title: '', line: '' }
      case 'rewinding':
        return action.kind === 'rewind'
          ? { title: 'Rewinding session', line: 'Rewinding session…' }
          : { title: '', line: '' }
      case 'rewound':
        return action.kind === 'rewind'
          ? { title: 'Rewound session', line: 'Rewound session' }
          : { title: '', line: '' }
      case 'rewindFailed':
        return action.kind === 'rewind'
          ? { title: 'Rewind failed', line: 'Rewind failed' }
          : { title: '', line: '' }
      case 'retryingResume':
        return action.kind === 'resume_retry'
          ? {
              title: 'Retrying session resume',
              line: 'Retrying session resume…',
            }
          : { title: '', line: '' }
      case 'resumeRetried':
        return action.kind === 'resume_retry'
          ? { title: 'Session resume retried', line: 'Session resume retried' }
          : { title: '', line: '' }
      case 'resumeRetryFailed':
        return action.kind === 'resume_retry'
          ? {
              title: 'Session resume retry failed',
              line: 'Session resume retry failed',
            }
          : { title: '', line: '' }
      case 'undeliveredMessageActionRunning':
        return action.kind === 'undelivered_message'
          ? {
              title: 'Updating undelivered message',
              line: 'Updating undelivered message…',
            }
          : { title: '', line: '' }
      case 'undeliveredMessageActionFailed':
        return action.kind === 'undelivered_message'
          ? {
              title: 'Undelivered message action failed',
              line: 'Undelivered message action failed',
            }
          : { title: '', line: '' }
      case 'sendingMessage':
        return { title: 'Sending message' }
      case 'messageSent':
        return { title: 'Message sent' }
      case 'sendMessageFailed':
        return { title: 'Could not send message' }
      case 'cancellingMessage':
        return { title: 'Cancelling message' }
      case 'messageCancelled':
        return { title: 'Message cancelled' }
      case 'cancelMessageFailed':
        return { title: 'Could not cancel message' }
      case 'runningCommand':
        return { title: 'Running command', line: 'Running command…' }
      case 'cancellingCommand':
        return { title: 'Cancelling command', line: 'Cancelling command…' }
      case 'cancelledCommand':
        return { title: 'Cancelled command', line: 'Cancelled command' }
      case 'ranCommand':
        return { title: 'Ran command', line: 'Ran command' }
      case 'commandFailed':
        return action.exitCode === undefined
          ? { title: 'Command failed', line: 'Command failed' }
          : {
              title: `Command failed · exit ${String(action.exitCode)}`,
              line: `Command failed (exit ${String(action.exitCode)})`,
            }
      case 'launching': {
        if (action.kind !== 'launch') return { title: '', line: '' }
        const engine =
          action.engine === 'claude'
            ? 'Claude Code'
            : action.engine === 'codex'
              ? 'Codex'
              : undefined
        const repoLabel =
          action.repo !== undefined && action.repo.length > 0
            ? ` in ${action.repo}`
            : ''
        return {
          title: 'Starting session',
          line: `Starting ${engine ?? 'session'}${repoLabel}…`,
        }
      }
      case 'launched':
        return { title: 'Session started', line: 'Session started' }
      case 'launchFailed':
        return {
          title: 'Could not start session',
          line: 'Could not start session',
        }
      case 'untilDoneNotifying':
        return { title: 'Wait result received' }
      case 'untilDoneSet': {
        const target = action.untilDoneTarget ?? 'the waited work is done'
        return { title: `Later until ${target}` }
      }
      case 'untilDoneResumed': {
        const target = action.untilDoneTarget ?? 'the waited work'
        return { title: `Resumed · ${target}` }
      }
      case 'untilDoneFailed': {
        const target = action.untilDoneTarget ?? 'the waited work'
        return { title: `Wait failed · ${target}` }
      }
      case 'restartingAll': {
        const title = action.runningTitle ?? 'Restarting all sessions'
        return { title, line: `${title}…` }
      }
      case 'restartedAll':
      case 'restartAllPartial': {
        const title = action.title ?? 'Restarted all sessions'
        return { title, line: title }
      }
      case 'restartAllFailed':
        return {
          title: 'Could not restart sessions',
          line: 'Could not restart sessions',
        }
      case 'cancelingAllRestarts':
        return {
          title: 'Canceling scheduled restarts',
          line: 'Canceling scheduled restarts…',
        }
      case 'canceledAllRestarts':
        return {
          title: 'Canceled scheduled restarts',
          line: 'Canceled scheduled restarts',
        }
      case 'cancelAllRestartsPartial':
        return {
          title: 'Some scheduled restarts could not be canceled',
          line: 'Some scheduled restarts could not be canceled',
        }
      case 'cancelAllRestartsFailed':
        return {
          title: 'Could not cancel scheduled restarts',
          line: 'Could not cancel scheduled restarts',
        }
      case 'settingWorkType':
        return action.kind === 'work_type'
          ? {
              title:
                action.workTypeName === undefined
                  ? 'Clearing work type'
                  : `Setting work type to ${action.workTypeName}`,
              line:
                action.workTypeName === undefined
                  ? 'Clearing work type…'
                  : `Setting work type to ${action.workTypeName}…`,
            }
          : { title: '', line: '' }
      case 'workTypeSet':
        return action.kind === 'work_type'
          ? { title: 'Work type updated', line: 'Work type updated' }
          : { title: '', line: '' }
      case 'workTypeFailed':
        return action.kind === 'work_type'
          ? {
              title: 'Work type update failed',
              line: 'Work type update failed',
            }
          : { title: '', line: '' }
      case 'sessionTaskRunning':
        return { title: action.runningTitle ?? '' }
      case 'sessionTaskSet':
      case 'sessionTaskFailed':
        return { title: action.title ?? '' }
    }
  })()
  const icon =
    action.status === 'merging' ||
    action.status === 'closing' ||
    action.status === 'deleting' ||
    action.status === 'rewinding' ||
    action.status === 'retryingResume' ||
    action.status === 'undeliveredMessageActionRunning' ||
    action.status === 'sendingMessage' ||
    action.status === 'cancellingMessage' ||
    action.status === 'runningCommand' ||
    action.status === 'cancellingCommand' ||
    action.status === 'reviewDocumentActionRunning' ||
    action.status === 'launching' ||
    action.status === 'untilDoneNotifying' ||
    action.status === 'restartingAll' ||
    action.status === 'cancelingAllRestarts' ||
    action.status === 'settingWorkType' ||
    action.status === 'sessionTaskRunning'
      ? 'running'
      : action.status === 'merged' ||
          action.status === 'closed' ||
          action.status === 'rewound' ||
          action.status === 'resumeRetried' ||
          action.status === 'ranCommand' ||
          action.status === 'reviewDocumentActionSucceeded' ||
          action.status === 'untilDoneResumed' ||
          action.status === 'messageSent' ||
          action.status === 'messageCancelled' ||
          action.status === 'launched' ||
          action.status === 'restartedAll' ||
          action.status === 'canceledAllRestarts' ||
          action.status === 'workTypeSet' ||
          action.status === 'sessionTaskSet'
        ? 'success'
        : action.status === 'queued' || action.status === 'untilDoneSet'
          ? 'queued'
          : isAsyncActionFailureStatus(action.status)
            ? 'failure'
            : 'neutral'
  return { ...labels, icon }
}

function reviewDocumentConflictCopy(actionLabel: string | undefined) {
  const refused =
    actionLabel === undefined
      ? 'Review action could not proceed'
      : refusedActionTitle(actionLabel)
  const title = `${refused} · draft was rewritten`
  return { title, line: title }
}
