import { useLayoutEffect, useRef, useState } from 'react'

import { DesktopConversationActionsMenu } from '#components/desktop-conversation-actions-menu'
import { MobileConversationActionsMenu } from '#components/mobile-conversation-actions-menu'
import { RestartSessionConfirmation } from '#components/restart-session-confirmation'
import type { SessionRowStatusData } from '#session-row-status'
import type { VibeMode } from '#types'
import type { WorkTypeOption, WorkTypeStatus } from '#work-type-api'

type ConversationHeaderActionsMenuProps = {
  isMobile: boolean
  sessionId: string
  session: SessionRowStatusData & { title: string }
  isDone: boolean
  isStarred: boolean
  vibeMode?: VibeMode | undefined
  open?: boolean | undefined
  restartAvailable: boolean
  restartWhenIdlePending: boolean
  onLater?: (() => void) | undefined
  onClose?: (() => void) | undefined
  onToggleStarred?: ((isStarred: boolean) => void) | undefined
  onEditTitle: () => void
  onOpenVibe?: (() => void) | undefined
  onRestartSession?:
    | ((
        sessionId: string,
        mode?: 'immediate' | 'whenIdle',
        reportErrorGlobally?: boolean,
      ) => undefined | Promise<string | null>)
    | undefined
  workTypes?: readonly WorkTypeOption[]
  repository?: string
  currentWorkType?: string | null
  workTypeStatus?: WorkTypeStatus | null
  skillModifiedAt?: string | null
  workTypeSelectorOpen?: boolean
  onWorkTypeSelectorOpenChange?: (open: boolean) => void
  workTypePending?: boolean
  onSelectWorkType?: (workType: string | null) => void
}

export function ConversationHeaderActionsMenu({
  isMobile,
  sessionId,
  session,
  isDone,
  isStarred,
  vibeMode,
  open,
  restartAvailable,
  restartWhenIdlePending,
  onLater,
  onClose,
  onToggleStarred,
  onEditTitle,
  onOpenVibe,
  onRestartSession,
  workTypes = [],
  repository = '',
  currentWorkType = null,
  workTypeStatus = null,
  skillModifiedAt = null,
  workTypeSelectorOpen = false,
  onWorkTypeSelectorOpenChange,
  workTypePending = false,
  onSelectWorkType,
}: ConversationHeaderActionsMenuProps) {
  const [restartConfirmationOpen, setRestartConfirmationOpen] = useState(false)
  const [restartError, setRestartError] = useState<string | null>(null)
  const menuTriggerRef = useRef<HTMLButtonElement>(null)
  const restoreMenuFocusOnCancel = useRef(false)
  const canRestart = restartAvailable && onRestartSession !== undefined

  useLayoutEffect(() => {
    if (restartConfirmationOpen || !restoreMenuFocusOnCancel.current) return
    restoreMenuFocusOnCancel.current = false
    menuTriggerRef.current?.focus()
  }, [restartConfirmationOpen])

  async function restart(mode?: 'immediate' | 'whenIdle') {
    setRestartError(null)
    const message = await onRestartSession?.(sessionId, mode, false)
    setRestartError(typeof message === 'string' ? message : null)
  }

  const menu = isMobile ? (
    <MobileConversationActionsMenu
      sessionId={sessionId}
      vibeMode={vibeMode}
      isDone={isDone}
      isStarred={isStarred}
      canRestart={canRestart}
      restartWhenIdlePending={restartWhenIdlePending}
      suppressFocusRestore={restartConfirmationOpen}
      triggerRef={menuTriggerRef}
      open={open}
      onLater={onLater}
      onClose={onClose}
      onToggleStarred={onToggleStarred}
      onEditTitle={onEditTitle}
      onOpenVibe={onOpenVibe}
      onRestart={() => {
        setRestartConfirmationOpen(true)
      }}
      onRestartWhenIdle={() => {
        void restart('whenIdle')
      }}
      repository={repository}
      workTypes={workTypes}
      currentWorkType={currentWorkType}
      workTypeStatus={workTypeStatus}
      skillModifiedAt={skillModifiedAt}
      workTypeSelectorOpen={workTypeSelectorOpen}
      {...(onWorkTypeSelectorOpenChange === undefined
        ? {}
        : { onWorkTypeSelectorOpenChange })}
      workTypePending={workTypePending}
      {...(onSelectWorkType === undefined ? {} : { onSelectWorkType })}
    />
  ) : canRestart ||
    onLater !== undefined ||
    onClose !== undefined ||
    onSelectWorkType !== undefined ? (
    <DesktopConversationActionsMenu
      canRestart={canRestart}
      restartWhenIdlePending={restartWhenIdlePending}
      suppressFocusRestore={restartConfirmationOpen}
      triggerRef={menuTriggerRef}
      open={open}
      onLater={onLater}
      onClose={onClose}
      onRestart={() => {
        setRestartConfirmationOpen(true)
      }}
      onRestartWhenIdle={() => {
        void restart('whenIdle')
      }}
      repository={repository}
      workTypes={workTypes}
      currentWorkType={currentWorkType}
      workTypeStatus={workTypeStatus}
      skillModifiedAt={skillModifiedAt}
      workTypePending={workTypePending}
      {...(onSelectWorkType === undefined ? {} : { onSelectWorkType })}
    />
  ) : null

  return (
    <div className="conversation-header-actions-menu">
      {menu}
      {restartError === null ? null : (
        <p className="conversation-restart-error" role="alert">
          {restartError}
        </p>
      )}
      {restartConfirmationOpen ? (
        <RestartSessionConfirmation
          mobile={isMobile}
          session={session}
          onCancel={() => {
            restoreMenuFocusOnCancel.current = true
            setRestartConfirmationOpen(false)
          }}
          onConfirm={() => {
            void restart()
            setRestartConfirmationOpen(false)
          }}
        />
      ) : null}
    </div>
  )
}
