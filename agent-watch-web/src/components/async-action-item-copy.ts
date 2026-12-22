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
      case 'editorUnsaved': {
        if (action.reviewDocumentAction === undefined) {
          return { title: '', line: '' }
        }
        const title = `${refusedActionTitle(action.reviewDocumentAction)} · editor has unsaved input`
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
      case 'runningCommand':
        return { title: 'Running command', line: 'Running command…' }
      case 'ranCommand':
        return { title: 'Ran command', line: 'Ran command' }
      case 'commandFailed':
        return action.exitCode === undefined
          ? { title: 'Command failed', line: 'Command failed' }
          : {
              title: `Command failed · exit ${String(action.exitCode)}`,
              line: `Command failed (exit ${String(action.exitCode)})`,
            }
      case 'commandTimedOut':
        return { title: 'Command timed out', line: 'Command timed out' }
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
      case 'untilDoneResumed': {
        const target = action.untilDoneTarget ?? 'the waited work'
        return { title: `Resumed · ${target}` }
      }
      case 'untilDoneFailed': {
        const target = action.untilDoneTarget ?? 'the waited work'
        return { title: `Wait failed · ${target}` }
      }
      case 'restartingAll':
        return {
          title: 'Restarting all sessions',
          line: 'Restarting all sessions…',
        }
      case 'restartedAll':
        return {
          title: 'Restarted all sessions',
          line: 'Restarted all sessions',
        }
      case 'restartAllPartial':
        return {
          title: 'Restart all completed with failures',
          line: 'Restart all completed with failures',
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
    }
  })()
  const icon =
    action.status === 'merging' ||
    action.status === 'closing' ||
    action.status === 'deleting' ||
    action.status === 'rewinding' ||
    action.status === 'retryingResume' ||
    action.status === 'undeliveredMessageActionRunning' ||
    action.status === 'runningCommand' ||
    action.status === 'reviewDocumentActionRunning' ||
    action.status === 'launching' ||
    action.status === 'untilDoneNotifying' ||
    action.status === 'restartingAll' ||
    action.status === 'cancelingAllRestarts' ||
    action.status === 'settingWorkType'
      ? 'running'
      : action.status === 'merged' ||
          action.status === 'closed' ||
          action.status === 'rewound' ||
          action.status === 'resumeRetried' ||
          action.status === 'ranCommand' ||
          action.status === 'reviewDocumentActionSucceeded' ||
          action.status === 'untilDoneResumed' ||
          action.status === 'launched' ||
          action.status === 'restartedAll' ||
          action.status === 'canceledAllRestarts' ||
          action.status === 'workTypeSet'
        ? 'success'
        : action.status === 'queued'
          ? 'queued'
          : isAsyncActionFailureStatus(action.status)
            ? 'failure'
            : 'neutral'
  return { ...labels, icon }
}

function reviewDocumentConflictCopy(actionLabel: string | undefined) {
  const title = (() => {
    switch (actionLabel) {
      case 'Create PR':
        return 'Did not create PR · draft was rewritten'
      case 'Submit PR':
        return 'Did not submit PR · draft was rewritten'
      case 'Post comment':
        return 'Did not post comment · draft was rewritten'
      case 'Post replies':
        return 'Did not post replies · draft was rewritten'
      case 'Update issue':
        return 'Did not update issue · draft was rewritten'
      case 'Create issue':
        return 'Did not create issue · draft was rewritten'
      case 'Save draft':
        return 'Did not save draft · draft was rewritten'
      case 'Send back':
        return 'Did not send back · draft was rewritten'
      case 'Approve for translation':
        return 'Did not approve for translation · draft was rewritten'
      case 'Approve draft':
        return 'Did not approve draft · draft was rewritten'
      default:
        return actionLabel?.startsWith('Update PR #') === true
          ? `Did not update ${actionLabel.slice('Update '.length)} · draft was rewritten`
          : 'Review action could not proceed · draft was rewritten'
    }
  })()
  return { title, line: title }
}
