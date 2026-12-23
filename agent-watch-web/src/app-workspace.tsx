import { useRef } from 'react'

import { AppWorkspaceLaterOverlays } from '#app-workspace-later-overlays'
import { openMessageFromWorkspace } from '#app-workspace-message-navigation'
import { AppWorkspaceSessionConfirmations } from '#app-workspace-session-confirmations'
import type { AppWorkspaceProps } from '#app-workspace-types'
import { AgentWatchNav } from '#components/agent-watch-nav'
import { BoardView } from '#components/board-view'
import { CommandPalette } from '#components/command-palette'
import { InboxConversationPanes } from '#components/inbox-conversation-panes'
import { MobileNavDrawer } from '#components/mobile-nav-drawer'
import { NewSessionForm } from '#components/new-session-form'
import { NewSessionPicker } from '#components/new-session-picker'
import { ResizableColumns } from '#components/resizable-columns'
import { RestartAllDialog } from '#components/restart-all-dialog'
import { UpdateNotice } from '#components/update-notice'
import { useAppWorkspaceSessionCallbacks } from '#use-app-workspace-session-callbacks'
import { useNavFolds } from '#use-nav-folds'

function reloadPage() {
  window.location.reload()
}

export function AppWorkspace({
  state,
  actions,
  updateNoticeVersion,
  savedViews,
  newSession,
  paletteShortcut,
}: AppWorkspaceProps) {
  const mainFocusRef = useRef<HTMLElement>(null)
  const onSelectInboxSession = useAppWorkspaceSessionCallbacks({
    newSessionMode: state.newSessionMode,
    setSelectedInboxRow: actions.setSelectedInboxRow,
    switchFromNewSessionToSession: actions.switchFromNewSessionToSession,
    openConversation: actions.openConversation,
  })
  const closeConfirmationSession = state.closeConfirmationSession
  const openSession =
    state.view === 'inbox' &&
    state.newSessionMode !== 'form' &&
    (!state.isMobile || state.showMobileConversation)
      ? state.selectedSession
      : undefined
  const navFolds = useNavFolds(state.sessions, openSession?.id, state.loaded)
  const mobileUpdateNotice =
    state.isMobile && updateNoticeVersion !== null ? (
      <UpdateNotice
        isMobile
        onDismiss={() => {
          actions.dismissUpdateNotice(updateNoticeVersion)
        }}
        onReload={reloadPage}
        version={updateNoticeVersion}
      />
    ) : undefined
  const inboxProps = {
    error: state.error ?? savedViews.storageError,
    connectionError: state.error,
    lastUpdatedAt: state.sessionsReceivedAt,
    loaded: state.loaded,
    sort: state.inboxSort,
    sortStorageAvailable: state.inboxSortStorageAvailable,
    onSortChange: actions.setInboxSort,
    selectedId: state.selectedId,
    selectedGroupId: state.selectedVisibleGroupId,
    sessions: state.inboxSessions,
    filterQuery: state.inboxFilterQuery,
    onFilterQueryChange: actions.setInboxFilterQuery,
    saveViewOpen: savedViews.saveViewOpen,
    saveViewName: savedViews.saveViewName,
    onSaveViewOpenChange: savedViews.setSaveViewOpen,
    onSaveViewNameChange: savedViews.setSaveViewName,
    onSaveView: savedViews.saveView,
    savedViews: savedViews.savedViewSummaries,
    onSelectSavedView: actions.selectInboxSavedView,
    onDeleteSavedView: savedViews.deleteView,
    showAllInProgress: state.showAllInProgress,
    onShowMore: () => {
      actions.setShowAllInProgress(true)
    },
    showAllWaiting: state.showAllWaiting,
    onShowMoreWaiting: () => {
      actions.setShowAllWaiting(true)
    },
    onSelect: onSelectInboxSession,
    onLater: actions.onLater,
    onCloseSession: actions.requestCloseSession,
    laterExpanded: state.laterExpanded,
    collapsedLaterGroupIds: state.collapsedLaterGroupIds,
    onToggleLaterGroup: actions.toggleLaterGroup,
    onToggleLater: () => {
      actions.setLaterExpanded((expanded) => !expanded)
    },
    onToggleToday: actions.toggleToday,
    todaySessions: state.todaySessions,
    onSelectToday: actions.openTodaySession,
    inProgressExpanded: state.inProgressExpanded,
    onToggleInProgress: () => {
      actions.setInProgressExpanded((expanded) => !expanded)
    },
    waitingExpanded: state.waitingExpanded,
    onToggleWaiting: () => {
      actions.setWaitingExpanded((expanded) => !expanded)
    },
    doneExpanded: state.doneExpanded,
    onToggleDone: () => {
      actions.setDoneExpanded((expanded) => !expanded)
    },
    onCloseDone: actions.closeDoneSessions,
    onOpenNavigation: () => {
      actions.setMobileNavOpen(true)
    },
    onOpenPalette: actions.openMobilePalette,
    onNewSession: () => {
      actions.openNewSession('form')
    },
  }
  const navigation = (
    <AgentWatchNav
      activeView={state.view}
      isMobile={state.isMobile}
      paletteShortcut={paletteShortcut}
      needsActionCount={state.needsActionCount}
      sessions={state.sessions}
      openSession={openSession}
      folds={navFolds}
      onViewChange={(nextView) => {
        actions.navigate((current) => ({
          ...current,
          view: nextView,
          conversationOpen: state.isMobile ? false : current.conversationOpen,
        }))
        actions.closeMobileNav()
      }}
      onSelectSession={actions.openSessionFromNavigation}
      onOpenPalette={actions.openMobilePalette}
      onNewSession={() => {
        actions.openNewSession('form')
      }}
      inboxCollapsed={state.inboxCollapsed}
      onToggleInbox={actions.toggleInbox}
      onCloseNavigation={actions.closeMobileNav}
    />
  )
  const main = (
    <main className="agent-watch-main" ref={mainFocusRef} tabIndex={-1}>
      {state.view === 'inbox' ? (
        <InboxConversationPanes
          inboxProps={inboxProps}
          sessions={state.sessions}
          selectedSession={state.selectedSession}
          linkedMessageId={state.messageId}
          linkedMessageRequestId={state.linkedMessageRequestId}
          onLinkedMessageConsumed={actions.clearLinkedMessage}
          sessionRefreshRevisions={state.sessionRefreshRevisions}
          isMobile={state.isMobile}
          showMobileConversation={state.showMobileConversation}
          inboxCollapsed={state.inboxCollapsed}
          sessionInfoOpen={state.sessionInfoOpen}
          sessionTabRequest={state.sessionTabRequest}
          onSessionViewChange={(sessionId, tabId) => {
            actions.setActiveSessionView((current) =>
              current?.sessionId === sessionId && current.tabId === tabId
                ? current
                : { sessionId, tabId },
            )
          }}
          onSessionTabRequestHandled={() => {
            actions.setSessionTabRequest(null)
          }}
          mobileNavOpen={state.mobileNavOpen}
          onOpenNavigation={() => {
            actions.setMobileNavOpen(true)
          }}
          onToggleSessionInfo={actions.toggleSessionInfo}
          onCloseSessionInfo={() => {
            actions.setSessionInfoOpen(false)
          }}
          onBack={actions.onBack}
          newSessionPane={
            state.newSessionMode === 'form' ? (
              <NewSessionForm
                isMobile={state.isMobile}
                pendingLaunch={state.pendingLaunch}
                mobileUpdateNotice={mobileUpdateNotice}
                onClose={actions.closeNewSession}
                onStart={actions.onStart}
                state={newSession}
              />
            ) : undefined
          }
          showMobileNewSession={state.newSessionMode === 'form'}
          onLater={actions.onLater}
          onCloseSession={actions.requestCloseSession}
          onRestartSession={actions.restartSession}
          onOptimisticSessionOperation={actions.dispatchSessionOperation}
          onSelectSession={(id) => {
            if (!actions.orderedSessions.some((session) => session.id === id)) {
              return
            }
            if (state.newSessionMode === 'form') {
              actions.switchFromNewSessionToSession(id, false)
              return
            }
            actions.selectSession(id)
          }}
          onOpenSessionTab={(id, tabId) => {
            if (!actions.orderedSessions.some((session) => session.id === id)) {
              return
            }
            actions.setSessionTabRequest({ sessionId: id, tabId })
            if (state.newSessionMode === 'form') {
              actions.switchFromNewSessionToSession(id, false)
              return
            }
            actions.selectSession(id)
          }}
          onSelectMessage={(sessionId, messageId) => {
            openMessageFromWorkspace(
              sessionId,
              messageId,
              actions.setSessionTabRequest,
              actions.openMessageFromNavigation,
            )
          }}
          composerFocusRequest={state.composerFocusRequest}
          onComposerFocusRequestHandled={actions.onComposerFocusRequestHandled}
          mobileUpdateNotice={mobileUpdateNotice}
        />
      ) : (
        <BoardView
          error={state.error}
          hideQuietProjects={state.hideQuietProjects}
          loaded={state.loaded}
          onHideQuietProjectsChange={actions.setHideQuietProjects}
          onNewSession={() => {
            actions.openNewSession('form')
          }}
          onSelectSession={actions.openSessionInInbox}
          projects={state.projects}
          focusedProjectName={state.focusedProjectName}
          isMobile={state.isMobile}
          mobileUpdateNotice={mobileUpdateNotice}
          onOpenNavigation={() => {
            actions.setMobileNavOpen(true)
          }}
          onOpenPalette={actions.openMobilePalette}
        />
      )}
    </main>
  )

  return (
    <div
      className="agent-watch-app"
      data-layout={state.isMobile ? 'mobile' : 'desktop'}
    >
      {!state.isMobile && updateNoticeVersion !== null ? (
        <UpdateNotice
          isMobile={false}
          onDismiss={() => {
            actions.dismissUpdateNotice(updateNoticeVersion)
          }}
          onReload={reloadPage}
          version={updateNoticeVersion}
        />
      ) : null}
      <div
        className="agent-watch-shell"
        data-layout={state.isMobile ? 'mobile' : 'desktop'}
        data-mobile-screen={
          state.showMobileConversation || state.newSessionMode === 'form'
            ? 'conversation'
            : 'inbox'
        }
      >
        {state.isMobile ? (
          main
        ) : (
          <ResizableColumns
            first={navigation}
            second={main}
            storageKey="agent-watch:navigation-width"
            firstSize={280}
            firstMinSize={160}
            secondMinSize={508}
            label="Resize navigation and content"
          />
        )}
        {state.isMobile ? (
          <MobileNavDrawer
            onClose={actions.closeMobileNav}
            open={state.mobileNavOpen}
          >
            {state.showMobileConversation && !state.mobileNavOpen
              ? null
              : navigation}
          </MobileNavDrawer>
        ) : null}
        <AppWorkspaceLaterOverlays
          isMobile={state.isMobile}
          laterMutationPending={state.laterMutationPending}
          laterSession={state.laterSession}
          laterSubmissionInFlight={actions.laterSubmissionInFlight}
          laterTimes={state.laterTimes}
          laterTimesError={state.laterTimesError}
          mainFocusRef={mainFocusRef}
          onBackNow={actions.submitBackNow}
          onCancel={actions.closeLater}
          onCloseWaitPalette={actions.closeWaitPalette}
          onOpenWaitPalette={actions.openWaitPalette}
          onSelectLater={actions.submitLater}
          onSubmitWaitForTargets={actions.submitWaitForTargets}
          waitPalette={state.waitPalette}
          waitPaletteOpen={state.waitPaletteOpen}
          waitPaletteSubmissionError={state.waitPaletteSubmissionError}
        />
        {state.commandPaletteOpen ? (
          <CommandPalette
            onClose={() => {
              actions.setCommandPaletteOpen(false)
            }}
            onLater={(id) => {
              actions.setCommandPaletteOpen(false)
              actions.onLater(id)
            }}
            onCloseSession={(id) => {
              actions.setCommandPaletteOpen(false)
              actions.requestCloseSession(id)
            }}
            onRestartSession={(operation) => {
              void actions.restartSession(operation.sessionId, operation.mode)
            }}
            onOpenInTerminal={(id) => {
              void actions.focusSession(id)
            }}
            onOpenProject={(project) => {
              actions.setCommandPaletteOpen(false)
              actions.setFocusedProjectName(project)
              actions.navigate((current) => ({
                ...current,
                selectedId: null,
                view: 'board',
                conversationOpen: false,
              }))
            }}
            onOpenSession={(id) => {
              actions.setCommandPaletteOpen(false)
              actions.openSessionInInbox(id)
            }}
            onOpenSessionBeside={(id) => {
              const query = new URLSearchParams({ session: id })
              if (state.isMobile) query.set('screen', 'conversation')
              window.open(
                `?${query.toString()}`,
                '_blank',
                'noopener,noreferrer',
              )
              actions.setCommandPaletteOpen(false)
            }}
            onRunCommand={(command) => {
              if (command.id === 'new-session') {
                actions.openNewSession('palette')
                return
              }
              void actions.runPaletteCommand(command)
            }}
            recentSessionIds={state.recentSessionIds}
            sessions={state.sessions}
            pendingFocusSessionId={state.pendingFocusSessionId}
            mobile={state.isMobile}
          />
        ) : null}
        {state.newSessionMode === 'palette' ? (
          <NewSessionPicker
            isMobile={state.isMobile}
            launchPending={state.pendingLaunch !== null}
            onOpenForm={() => {
              actions.openNewSession('form')
            }}
            onClose={actions.closeNewSession}
            onStart={actions.onStart}
            state={newSession}
          />
        ) : null}
        {state.restartAllDialogState === null ? null : (
          <RestartAllDialog
            mobile={state.isMobile}
            state={state.restartAllDialogState}
            onCancel={actions.cancelRestartAllDialog}
            onEngineChange={(engine) => {
              void actions.changeRestartAllEngine(engine)
            }}
            onUpdateToLatestModelChange={
              actions.changeRestartAllUpdateToLatestModel
            }
            onConfirm={() => {
              actions.confirmRestartAll()
            }}
          />
        )}
        <AppWorkspaceSessionConfirmations
          isMobile={state.isMobile}
          closeConfirmationSession={closeConfirmationSession}
          closeConfirmationChildren={state.closeConfirmationChildren}
          discardConfirmation={state.discardConfirmation}
          onCancelClose={actions.cancelCloseConfirmation}
          onConfirmClose={actions.confirmCloseSession}
          onCancelDiscard={actions.cancelDiscardConfirmation}
          onConfirmDiscard={actions.confirmDiscardChanges}
        />
      </div>
    </div>
  )
}
