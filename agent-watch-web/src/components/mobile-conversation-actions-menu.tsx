import '#components/conversation-actions-positioner.css'
import '#components/work-type-menu.css'

import { Menu } from '@base-ui/react/menu'
import {
  Check,
  Clock3,
  Copy,
  Ellipsis,
  Hourglass,
  Pencil,
  Pin,
  RotateCcw,
  Star,
  X,
  Zap,
  ZapOff,
} from 'lucide-react'
import { type Ref, useState } from 'react'

import { MobileSheet } from '#components/mobile-sheet'
import { PersistentWorkTypeStatus } from '#components/persistent-work-type-status'
import { useCopySessionId } from '#components/use-copy-session-id'
import { VibeIndicator } from '#components/vibe-indicator'
import type { VibeMode } from '#types'
import { vibeModeIsOn, vibeModeShortLabel } from '#vibe-mode'
import type { WorkTypeOption, WorkTypeStatus } from '#work-type-api'

type MobileConversationActionsMenuProps = {
  sessionId: string
  vibeMode?: VibeMode | undefined
  isDone: boolean
  isStarred: boolean
  canRestart?: boolean
  restartWhenIdlePending?: boolean
  suppressFocusRestore?: boolean | undefined
  triggerRef?: Ref<HTMLButtonElement> | undefined
  open?: boolean | undefined
  onLater?: (() => void) | undefined
  onClose?: (() => void) | undefined
  onToggleStarred?: ((isStarred: boolean) => void) | undefined
  onEditTitle: () => void
  onOpenVibe?: (() => void) | undefined
  onRestart?: () => void
  onRestartWhenIdle?: () => void
  workTypes?: readonly WorkTypeOption[]
  repository?: string | undefined
  currentWorkType?: string | null
  workTypeStatus?: WorkTypeStatus | null
  skillModifiedAt?: string | null
  workTypeSelectorOpen?: boolean
  onWorkTypeSelectorOpenChange?: (open: boolean) => void
  workTypePending?: boolean
  onSelectWorkType?: (workType: string | null) => void
}

export function MobileConversationActionsMenu({
  sessionId,
  vibeMode,
  isDone,
  isStarred,
  canRestart = false,
  restartWhenIdlePending = false,
  suppressFocusRestore = false,
  triggerRef,
  open,
  onLater,
  onClose,
  onToggleStarred,
  onEditTitle,
  onOpenVibe,
  onRestart,
  onRestartWhenIdle,
  workTypes = [],
  repository = 'this repository',
  currentWorkType = null,
  workTypeStatus = null,
  skillModifiedAt = null,
  workTypeSelectorOpen,
  onWorkTypeSelectorOpenChange,
  workTypePending = false,
  onSelectWorkType,
}: MobileConversationActionsMenuProps) {
  const [isMenuOpen, setIsMenuOpen] = useState(false)
  const [internalWorkTypeSelectorOpen, setInternalWorkTypeSelectorOpen] =
    useState(false)
  const { status: copySessionIdStatus, copySessionId } =
    useCopySessionId(sessionId)
  const isOpen = open ?? isMenuOpen
  const isWorkTypeSelectorOpen =
    workTypeSelectorOpen ?? internalWorkTypeSelectorOpen
  const setWorkTypeSelectorOpen = (nextOpen: boolean) => {
    if (workTypeSelectorOpen === undefined) {
      setInternalWorkTypeSelectorOpen(nextOpen)
    }
    onWorkTypeSelectorOpenChange?.(nextOpen)
  }

  return (
    <>
      <Menu.Root
        open={isOpen}
        onOpenChange={(nextOpen) => {
          if (open === undefined) setIsMenuOpen(nextOpen)
        }}
      >
        <Menu.Trigger
          ref={triggerRef}
          className="mobile-conversation-more cursor-pointer"
          type="button"
          aria-label="More actions"
          title="More actions"
        >
          <Ellipsis aria-hidden="true" size={20} />
        </Menu.Trigger>
        <Menu.Portal>
          <Menu.Positioner
            className="conversation-actions-positioner"
            side="bottom"
            align="end"
            sideOffset={10}
          >
            <Menu.Popup
              className="mobile-conversation-actions-menu"
              aria-label="Session actions"
              finalFocus={suppressFocusRestore ? false : undefined}
            >
              {vibeMode === undefined || onOpenVibe === undefined ? null : (
                <Menu.Item
                  className="mobile-conversation-actions-menu-item mobile-conversation-actions-menu-vibe"
                  onClick={onOpenVibe}
                >
                  {vibeModeIsOn(vibeMode) ? (
                    <VibeIndicator mode={vibeMode} size={16} />
                  ) : vibeMode.mode === 'repo_disabled' ? (
                    <ZapOff aria-hidden="true" size={16} />
                  ) : (
                    <Zap aria-hidden="true" size={16} />
                  )}
                  <span>Vibe mode</span>
                  <span className="mobile-conversation-actions-menu-state">
                    {vibeModeShortLabel(vibeMode)}
                  </span>
                  <span
                    className="mobile-conversation-actions-menu-chevron"
                    aria-hidden="true"
                  >
                    ›
                  </span>
                </Menu.Item>
              )}
              {onSelectWorkType === undefined ? null : (
                <Menu.Item
                  className="mobile-conversation-actions-menu-item"
                  onClick={() => {
                    setWorkTypeSelectorOpen(true)
                  }}
                >
                  <Pin aria-hidden="true" size={16} />
                  <span>Work type</span>
                  <span className="mobile-conversation-actions-menu-state">
                    {currentWorkType ?? 'None'}
                  </span>
                </Menu.Item>
              )}
              {onLater === undefined ? null : (
                <Menu.Item
                  className="mobile-conversation-actions-menu-item"
                  onClick={() => {
                    onLater()
                  }}
                >
                  <Clock3 aria-hidden="true" size={16} />
                  <span>Later</span>
                </Menu.Item>
              )}
              {isDone && onClose !== undefined ? (
                <Menu.Item
                  className="mobile-conversation-actions-menu-item"
                  onClick={() => {
                    onClose()
                  }}
                >
                  <X aria-hidden="true" size={16} />
                  <span>Close</span>
                </Menu.Item>
              ) : null}
              {onToggleStarred === undefined ? null : (
                <Menu.Item
                  className="mobile-conversation-actions-menu-item"
                  onClick={() => {
                    onToggleStarred(!isStarred)
                  }}
                >
                  <Star
                    aria-hidden="true"
                    className="mobile-conversation-actions-menu-star"
                    fill={isStarred ? 'currentColor' : 'none'}
                    size={16}
                  />
                  <span>
                    {isStarred ? 'Remove from Starred' : 'Add to Starred'}
                  </span>
                </Menu.Item>
              )}
              <Menu.Item
                className="mobile-conversation-actions-menu-item"
                onClick={() => {
                  copySessionId()
                }}
              >
                <Copy aria-hidden="true" size={16} />
                <span>
                  {copySessionIdStatus === 'copied'
                    ? 'Session ID copied'
                    : copySessionIdStatus === 'failed'
                      ? 'Copy failed'
                      : 'Copy session ID'}
                </span>
              </Menu.Item>
              <Menu.Item
                className="mobile-conversation-actions-menu-item"
                onClick={onEditTitle}
              >
                <Pencil aria-hidden="true" size={16} />
                <span>Edit title</span>
              </Menu.Item>
              {canRestart && onRestart !== undefined ? (
                <>
                  <Menu.Item
                    className="mobile-conversation-actions-menu-item mobile-conversation-actions-menu-restart"
                    onClick={onRestart}
                  >
                    <RotateCcw aria-hidden="true" size={16} />
                    <span>Restart session…</span>
                  </Menu.Item>
                  {onRestartWhenIdle === undefined ? null : (
                    <Menu.Item
                      className="mobile-conversation-actions-menu-item"
                      disabled={restartWhenIdlePending}
                      onClick={onRestartWhenIdle}
                    >
                      <Hourglass aria-hidden="true" size={16} />
                      <span>Restart when idle</span>
                    </Menu.Item>
                  )}
                </>
              ) : null}
              {!isDone && onClose !== undefined ? (
                <Menu.Item
                  className="mobile-conversation-actions-menu-item mobile-conversation-actions-menu-close"
                  onClick={onClose}
                >
                  <X aria-hidden="true" size={16} />
                  <span>Close session…</span>
                </Menu.Item>
              ) : null}
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      {copySessionIdStatus === 'idle' ? null : (
        <span
          className={`mobile-conversation-copy-status${copySessionIdStatus === 'failed' ? ' is-failed' : ''}`}
          role="status"
        >
          {copySessionIdStatus === 'copied' ? (
            <Check aria-hidden="true" size={15} />
          ) : (
            <X aria-hidden="true" size={15} />
          )}
          {copySessionIdStatus === 'copied'
            ? 'Session ID copied'
            : 'Could not copy session ID'}
        </span>
      )}
      {isWorkTypeSelectorOpen && onSelectWorkType !== undefined ? (
        <MobileSheet
          className="mobile-work-type-sheet"
          label="Work type"
          onClose={() => {
            setWorkTypeSelectorOpen(false)
          }}
          presentation="bottom"
          portal
        >
          <div className="mobile-work-type-sheet-content">
            <PersistentWorkTypeStatus
              cardHeading="Work type"
              presentation="card"
              skillModifiedAt={skillModifiedAt}
              status={workTypeStatus}
              workType={currentWorkType}
            />
            {workTypes.length === 0 ? null : (
              <>
                <div className="work-type-menu-divider" />
                <div className="work-type-menu-list">
                  <div className="work-type-menu-heading">
                    Work types in {repository}
                  </div>
                  <div
                    aria-label="Work type"
                    className="work-type-menu-options"
                    role="group"
                  >
                    {workTypes.map((workType) => (
                      <div key={workType.name}>
                        <button
                          aria-checked={currentWorkType === workType.name}
                          className="mobile-work-type-option"
                          disabled={workTypePending}
                          role="radio"
                          type="button"
                          onClick={() => {
                            onSelectWorkType(workType.name)
                            setWorkTypeSelectorOpen(false)
                          }}
                        >
                          {currentWorkType === workType.name ? (
                            <Check aria-hidden="true" size={16} />
                          ) : (
                            <span className="mobile-work-type-option-icon-space" />
                          )}
                          <span className="work-type-menu-option-copy">
                            {workType.name}
                          </span>
                          {workType.persistent ? (
                            <span className="work-type-menu-persistent">
                              <Pin aria-hidden="true" size={11} />
                              persistent
                            </span>
                          ) : null}
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              </>
            )}
            {workTypes.length > 0 || currentWorkType !== null ? (
              <div className="work-type-menu-footer">
                {workTypes.length === 0 ? null : (
                  <span>Applies at the next hook</span>
                )}
                {currentWorkType === null ? null : (
                  <button
                    className="mobile-work-type-clear"
                    disabled={workTypePending}
                    type="button"
                    onClick={() => {
                      onSelectWorkType(null)
                      setWorkTypeSelectorOpen(false)
                    }}
                  >
                    <X aria-hidden="true" size={16} />
                    Clear role
                  </button>
                )}
              </div>
            ) : null}
          </div>
        </MobileSheet>
      ) : null}
    </>
  )
}
