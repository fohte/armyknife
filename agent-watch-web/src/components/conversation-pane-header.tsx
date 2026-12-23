import '#components/conversation-pane-view.css'
import '#components/mobile-conversation-layout.css'

import { Button } from '@fohte/ui/button'
import {
  ChevronLeft,
  PanelRightClose,
  PanelRightOpen,
  Pencil,
  Star,
} from 'lucide-react'
import { type SubmitEvent, useContext, useState } from 'react'
import { createPortal } from 'react-dom'

import { ConversationHeaderActionsMenu } from '#components/conversation-header-actions-menu'
import { ConversationHeaderContext } from '#components/conversation-header-context'
import type { ConversationPaneHeaderProps } from '#components/conversation-pane-header-props'
import { ConversationParentLink } from '#components/conversation-parent-link'
import { MergeBand } from '#components/merge-band'
import { OpenInTerminalAction } from '#components/open-in-terminal-action'
import { PullRequestMergeConfirmation } from '#components/pull-request-merge-confirmation'
import { SessionHeading } from '#components/session-heading'
import { getSessionPullRequests } from '#components/session-pull-request-utils'
import {
  SessionPullRequests,
  SessionPullRequestStatusBadge,
  sessionPullRequestStatusLabel,
} from '#components/session-pull-requests'
import { StarredSessionToggle } from '#components/starred-session-toggle'
import { useConversationPaneHeaderMerge } from '#components/use-conversation-pane-header-merge'
import { VibeIndicator } from '#components/vibe-indicator'
import { VibeModeControl } from '#components/vibe-mode-control'
import { ReferencedSessionsContext } from '#referenced-sessions'

export function ConversationPaneHeader({
  session,
  vibeMode: requestedVibeMode = session.vibeMode,
  actions,
  isMobile,
  statusPanelOpen,
  backgroundTasks,
  openInTerminalStatus,
  isToday: isStarred,
  titleEditing = false,
  mobileActionsMenuOpen,
  pullRequestsOpen,
  pullRequestListTarget = null,
  worktreePathTooltipOpen,
  activityFailed = false,
  mobileNavOpen = false,
  mergeBandTarget = null,
  onAction,
  onOpenInTerminal,
  onSelectSession,
  onToggleStatusPanel,
  onOpenTasks = () => undefined,
  onToggleToday: toggleToday,
  onBack,
  onOpenNavigation,
  onLater: later,
  onClose: close,
  onRestartSession,
  workTypes = [],
  workTypeStatus = null,
  skillModifiedAt = null,
  workTypePending = false,
  onSelectWorkType,
}: ConversationPaneHeaderProps) {
  // Later, Close and Star act only on listed sessions, and the server refuses
  // Vibe mode for an ended one.
  const unlisted = session.isUnlisted === true
  const vibeMode = unlisted ? undefined : requestedVibeMode
  const isToday = !unlisted && isStarred
  const onToggleToday = unlisted ? undefined : toggleToday
  const onLater = unlisted ? undefined : later
  const onClose = unlisted ? undefined : close
  const references = useContext(ReferencedSessionsContext)
  const [isEditingTitle, setIsEditingTitle] = useState(titleEditing)
  const [titleDraft, setTitleDraft] = useState(session.title)
  const [isSavingTitle, setIsSavingTitle] = useState(false)
  const [internalPullRequestListOpen, setInternalPullRequestListOpen] =
    useState(false)
  const pullRequestListOpen = pullRequestsOpen ?? internalPullRequestListOpen
  const setPullRequestListOpen = (open: boolean) => {
    setInternalPullRequestListOpen(open)
    if (isMobile && !open && statusPanelOpen) onToggleStatusPanel()
  }
  const [mobileVibeOpen, setMobileVibeOpen] = useState(false)
  const currentWorkType =
    workTypeStatus === null
      ? (session.workType ?? null)
      : workTypeStatus.work_type
  const canRestart = actions?.restart === true && onRestartSession !== undefined
  const restartWhenIdlePending = session.restartWhenIdle === true
  const pullRequests = getSessionPullRequests(session)
  const contextProps = {
    session,
    onOpenTasks,
    worktreePathTooltipOpen,
  }
  const merge = useConversationPaneHeaderMerge({
    session,
    pullRequests,
    setPullRequestListOpen,
  })
  const { mergeRows, hasMergeFailure } = merge
  const mergeStatusFor = (target: (typeof pullRequests)[number]) =>
    merge.mergeStatusFor(target)
  const pullRequestStatusLabel = sessionPullRequestStatusLabel(
    pullRequests,
    mergeStatusFor,
  )
  const mobileStatusPanelLabel = `${statusPanelOpen ? 'Close' : 'Open'} session status panel${pullRequestStatusLabel === null ? '' : `. ${pullRequestStatusLabel}`}`
  const mergeErrorFor = (target: (typeof pullRequests)[number]) =>
    merge.mergeActionFor(target)?.error
  const canRetryMerge = (target: (typeof pullRequests)[number]) =>
    merge.isMergeable(target)
  const retryMerge = (target: (typeof pullRequests)[number]) => {
    const action = merge.mergeActionFor(target)
    if (action?.status === 'mergeFailed') merge.retryMerge(action.id)
  }
  const mergeBand =
    mergeBandTarget === null
      ? null
      : createPortal(
          <MergeBand
            rows={mergeRows}
            isMobile={isMobile}
            onMerge={merge.openMergeConfirmation}
            onRetry={retryMerge}
          />,
          mergeBandTarget,
        )
  const saveTitle = async (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault()
    setIsSavingTitle(true)
    const saved = await onAction('title', { title: titleDraft })
    setIsSavingTitle(false)
    if (!saved) return
    // Nothing else updates the title of an unlisted session.
    references?.store.refresh([session.id])
    setIsEditingTitle(false)
  }

  const editTitle = () => {
    setTitleDraft(session.title)
    setIsEditingTitle(true)
  }

  const handleTitleSubmit = (event: SubmitEvent<HTMLFormElement>) => {
    void saveTitle(event)
  }

  const titleHeading = isEditingTitle ? (
    <form className="session-title-editor" onSubmit={handleTitleSubmit}>
      <input
        aria-label="Session title"
        autoFocus
        value={titleDraft}
        disabled={isSavingTitle}
        onChange={(event) => {
          setTitleDraft(event.currentTarget.value)
        }}
      />
      <Button
        className="cursor-pointer"
        type="submit"
        variant="plain"
        disabled={isSavingTitle}
      >
        {isSavingTitle ? 'Saving…' : 'Save'}
      </Button>
      <Button
        className="cursor-pointer"
        type="button"
        variant="plain"
        disabled={isSavingTitle}
        onClick={() => {
          setTitleDraft(session.title)
          setIsEditingTitle(false)
        }}
      >
        Cancel
      </Button>
    </form>
  ) : (
    <div className="session-title-heading">
      <SessionHeading
        title={session.title}
        {...(isMobile ? {} : { sessionId: session.id })}
      />
      {isMobile || vibeMode === undefined ? null : (
        <VibeModeControl
          sessionId={session.id}
          repo={session.repo}
          mode={vibeMode}
        />
      )}
      {isMobile ? null : (
        <Button
          className="session-title-edit cursor-pointer"
          type="button"
          variant="plain"
          aria-label="Edit session title"
          title="Edit session title"
          onClick={editTitle}
        >
          <Pencil aria-hidden="true" size={15} />
        </Button>
      )}
    </div>
  )

  return (
    <header className="conversation-header">
      {isMobile ? (
        <>
          <div className="mobile-conversation-navigation">
            <Button
              className="mobile-conversation-back cursor-pointer"
              type="button"
              variant="plain"
              aria-label="Back to Inbox"
              onClick={onBack}
            >
              <ChevronLeft
                aria-hidden="true"
                size={30}
                strokeWidth={2.5}
                style={{ width: '30px', height: '30px' }}
              />
            </Button>
            <button
              className="mobile-conversation-nav-toggle cursor-pointer"
              type="button"
              aria-label={
                activityFailed
                  ? 'Open navigation, Activity has failed actions'
                  : 'Open navigation'
              }
              aria-haspopup="dialog"
              aria-expanded={mobileNavOpen}
              onClick={onOpenNavigation}
            >
              <svg
                width="22"
                height="22"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M4 5h16" />
                <path d="M4 12h16" />
                <path d="M4 19h16" />
              </svg>
              {activityFailed ? (
                <span
                  className="mobile-conversation-nav-failure"
                  aria-hidden="true"
                />
              ) : null}
            </button>
          </div>
          <div className="mobile-conversation-title">
            <ConversationParentLink
              parent={session.parent}
              isMobile
              onSelectSession={onSelectSession}
            />
            <div className="mobile-conversation-title-row">
              {isToday ? (
                <Star
                  aria-label="Starred"
                  className="mobile-conversation-starred"
                  role="img"
                  size={13}
                />
              ) : null}
              {titleHeading}
              {vibeMode === undefined ? null : (
                <VibeIndicator mode={vibeMode} size={13} />
              )}
            </div>
          </div>
          <div className="mobile-conversation-header-actions">
            <Button
              className={`mobile-conversation-status-toggle${hasMergeFailure ? ' is-merge-failed' : ''}`}
              type="button"
              variant="plain"
              aria-label={mobileStatusPanelLabel}
              aria-expanded={statusPanelOpen}
              aria-controls="session-status-panel"
              title={mobileStatusPanelLabel}
              onClick={() => {
                onToggleStatusPanel()
              }}
            >
              {statusPanelOpen ? (
                <PanelRightClose
                  aria-hidden="true"
                  size={18}
                  style={{ width: '18px', height: '18px' }}
                />
              ) : (
                <PanelRightOpen
                  aria-hidden="true"
                  size={18}
                  style={{ width: '18px', height: '18px' }}
                />
              )}
              {pullRequests.length > 0 ? (
                <SessionPullRequestStatusBadge
                  pullRequests={pullRequests}
                  mergeStatus={mergeStatusFor}
                />
              ) : null}
            </Button>
            <ConversationHeaderActionsMenu
              isMobile
              sessionId={session.id}
              session={session}
              vibeMode={vibeMode}
              isDone={session.category === 'done'}
              isStarred={isToday}
              restartAvailable={canRestart}
              restartWhenIdlePending={restartWhenIdlePending}
              {...(mobileActionsMenuOpen === undefined
                ? {}
                : { open: mobileActionsMenuOpen })}
              {...(onLater === undefined ? {} : { onLater })}
              {...(onClose === undefined ? {} : { onClose })}
              {...(onToggleToday === undefined
                ? {}
                : { onToggleStarred: onToggleToday })}
              onEditTitle={editTitle}
              onOpenVibe={() => {
                setMobileVibeOpen(true)
              }}
              onRestartSession={onRestartSession}
              repository={session.repo}
              workTypes={workTypes}
              currentWorkType={currentWorkType}
              workTypeStatus={workTypeStatus}
              skillModifiedAt={skillModifiedAt}
              workTypePending={workTypePending}
              {...(onSelectWorkType === undefined ? {} : { onSelectWorkType })}
            />
            {vibeMode === undefined ? null : (
              <VibeModeControl
                sessionId={session.id}
                repo={session.repo}
                mode={vibeMode}
                isMobile
                open={mobileVibeOpen}
                onOpenChange={setMobileVibeOpen}
              />
            )}
          </div>
          <ConversationHeaderContext {...contextProps} isMobile />
        </>
      ) : (
        <>
          <div className="conversation-header-copy">
            <ConversationHeaderContext
              {...contextProps}
              desktopActions={
                <div className="conversation-header-actions">
                  <Button
                    className="conversation-status-panel-toggle"
                    type="button"
                    variant="plain"
                    aria-label={
                      statusPanelOpen
                        ? 'Close session status panel'
                        : 'Open session status panel'
                    }
                    aria-expanded={statusPanelOpen}
                    aria-controls="session-status-panel"
                    title={
                      statusPanelOpen
                        ? 'Close session status panel'
                        : 'Open session status panel'
                    }
                    onClick={() => {
                      onToggleStatusPanel()
                    }}
                  >
                    {statusPanelOpen ? (
                      <PanelRightClose aria-hidden="true" size={15} />
                    ) : (
                      <PanelRightOpen aria-hidden="true" size={15} />
                    )}
                    {backgroundTasks.length > 0 ? (
                      <span className="conversation-status-panel-count">
                        {backgroundTasks.length}
                      </span>
                    ) : null}
                  </Button>
                  {unlisted ? null : (
                    <StarredSessionToggle
                      className="conversation-today-toggle"
                      size="desktop"
                      isStarred={isToday}
                      onToggleToday={onToggleToday}
                    />
                  )}
                  <SessionPullRequests
                    pullRequests={pullRequests}
                    repo={session.repo}
                    isMobile={false}
                    open={pullRequestListOpen}
                    mergeStatus={mergeStatusFor}
                    canRetryMerge={canRetryMerge}
                    mergeError={mergeErrorFor}
                    onMerge={merge.openMergeConfirmation}
                    onRetryMerge={retryMerge}
                    onOpenChange={setPullRequestListOpen}
                  />
                  {session.category === 'done' && onClose !== undefined ? (
                    <Button
                      className="conversation-close cursor-pointer"
                      type="button"
                      variant="plain"
                      onClick={onClose}
                    >
                      Close
                    </Button>
                  ) : null}
                  {(session.category === 'done'
                    ? canRestart
                    : onClose !== undefined || canRestart) ||
                  onSelectWorkType !== undefined ? (
                    <ConversationHeaderActionsMenu
                      isMobile={false}
                      sessionId={session.id}
                      session={session}
                      isDone={session.category === 'done'}
                      isStarred={isToday}
                      restartAvailable={canRestart}
                      restartWhenIdlePending={restartWhenIdlePending}
                      {...(onLater === undefined ? {} : { onLater })}
                      {...(session.category === 'done' || onClose === undefined
                        ? {}
                        : { onClose })}
                      onEditTitle={editTitle}
                      onRestartSession={onRestartSession}
                      repository={session.repo}
                      workTypes={workTypes}
                      currentWorkType={currentWorkType}
                      workTypeStatus={workTypeStatus}
                      skillModifiedAt={skillModifiedAt}
                      workTypePending={workTypePending}
                      {...(onSelectWorkType === undefined
                        ? {}
                        : { onSelectWorkType })}
                    />
                  ) : null}
                  {actions?.openInTerminal === true ? (
                    <OpenInTerminalAction
                      status={openInTerminalStatus}
                      onClick={onOpenInTerminal}
                    />
                  ) : null}
                </div>
              }
            />
            <div className="conversation-desktop-title">
              <ConversationParentLink
                parent={session.parent}
                onSelectSession={onSelectSession}
              />
              {titleHeading}
            </div>
          </div>
        </>
      )}
      {isMobile && pullRequestListTarget !== null && pullRequests.length > 0
        ? createPortal(
            <SessionPullRequests
              pullRequests={pullRequests}
              repo={session.repo}
              isMobile
              presentation="list"
              open={false}
              mergeStatus={mergeStatusFor}
              canRetryMerge={canRetryMerge}
              mergeError={mergeErrorFor}
              onMerge={merge.openMergeConfirmation}
              onRetryMerge={retryMerge}
              onOpenChange={setPullRequestListOpen}
            />,
            pullRequestListTarget,
          )
        : null}
      {mergeBand}
      {merge.mergeConfirmationOpen && merge.mergeTarget !== null ? (
        <PullRequestMergeConfirmation
          number={merge.mergeTarget.number}
          repository={`${merge.mergeTarget.owner}/${merge.mergeTarget.repo}`}
          headSha={merge.mergeTarget.expectedHeadSha}
          merging={merge.isMerging(merge.mergeTarget)}
          mobile={isMobile}
          onCancel={merge.closeMergeConfirmation}
          onConfirm={() => {
            merge.confirmMerge()
          }}
        />
      ) : null}
    </header>
  )
}
