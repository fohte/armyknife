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
} from 'lucide-react'
import { type Ref, useState } from 'react'

import { MobileSheet } from '#components/mobile-sheet'
import { useCopySessionId } from '#components/use-copy-session-id'
import { VibeIndicator } from '#components/vibe-indicator'
import type { VibeMode } from '#types'
import { vibeModeShortLabel } from '#vibe-mode'
import type { WorkTypeOption } from '#work-type-api'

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
  currentWorkType?: string | null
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
  currentWorkType = null,
  workTypePending = false,
  onSelectWorkType,
}: MobileConversationActionsMenuProps) {
  const [isMenuOpen, setIsMenuOpen] = useState(false)
  const [workTypeSelectorOpen, setWorkTypeSelectorOpen] = useState(false)
  const { status: copySessionIdStatus, copySessionId } =
    useCopySessionId(sessionId)
  const isOpen = open ?? isMenuOpen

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
          <Menu.Positioner side="bottom" align="end" sideOffset={10}>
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
                  <VibeIndicator mode={vibeMode} size={16} />
                  <span>Vibe mode</span>
                  <span className="mobile-conversation-actions-menu-state">
                    {vibeModeShortLabel(vibeMode)}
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
                    {currentWorkType ?? ''}
                  </span>
                </Menu.Item>
              )}
              <Menu.Item
                className="mobile-conversation-actions-menu-item"
                onClick={() => {
                  onLater?.()
                }}
              >
                <Clock3 aria-hidden="true" size={16} />
                <span>Later</span>
              </Menu.Item>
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
              <Menu.Item
                className="mobile-conversation-actions-menu-item"
                onClick={() => {
                  onToggleStarred?.(!isStarred)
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
      {workTypeSelectorOpen && onSelectWorkType !== undefined ? (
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
            <h2>Work type</h2>
            {workTypes.length === 0 ? (
              <p className="mobile-work-type-empty">No work types available</p>
            ) : (
              <ul className="mobile-work-type-options">
                {workTypes.map((workType) => (
                  <li key={workType.name}>
                    <button
                      className="mobile-work-type-option"
                      disabled={workTypePending}
                      type="button"
                      onClick={() => {
                        onSelectWorkType(workType.name)
                        setWorkTypeSelectorOpen(false)
                      }}
                    >
                      {currentWorkType === workType.name ? (
                        <Check aria-hidden="true" size={16} />
                      ) : workType.persistent ? (
                        <Pin aria-hidden="true" size={16} />
                      ) : (
                        <span className="mobile-work-type-option-icon-space" />
                      )}
                      <span className="mobile-work-type-option-copy">
                        <span>{workType.name}</span>
                        {workType.persistent ? (
                          <small>Applies at the next hook</small>
                        ) : null}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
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
        </MobileSheet>
      ) : null}
    </>
  )
}
