import { Menu } from '@base-ui/react/menu'
import {
  Check,
  ChevronRight,
  Clock3,
  Ellipsis,
  Hourglass,
  Pin,
  RotateCcw,
  X,
} from 'lucide-react'
import type { Ref } from 'react'

import type { WorkTypeOption } from '#work-type-api'

type DesktopConversationActionsMenuProps = {
  canRestart?: boolean
  restartWhenIdlePending?: boolean
  suppressFocusRestore?: boolean | undefined
  triggerRef?: Ref<HTMLButtonElement> | undefined
  open?: boolean | undefined
  onClose?: (() => void) | undefined
  onLater?: (() => void) | undefined
  onRestart?: () => void
  onRestartWhenIdle?: () => void
  workTypes?: readonly WorkTypeOption[]
  currentWorkType?: string | null
  workTypePending?: boolean
  onSelectWorkType?: (workType: string | null) => void
}

export function DesktopConversationActionsMenu({
  canRestart = false,
  restartWhenIdlePending = false,
  suppressFocusRestore = false,
  triggerRef,
  open,
  onClose,
  onLater,
  onRestart,
  onRestartWhenIdle,
  workTypes = [],
  currentWorkType = null,
  workTypePending = false,
  onSelectWorkType,
}: DesktopConversationActionsMenuProps) {
  return (
    <Menu.Root open={open}>
      <Menu.Trigger
        ref={triggerRef}
        aria-label="More session actions"
        className="conversation-more cursor-pointer"
        title="More session actions"
        type="button"
      >
        <Ellipsis aria-hidden="true" size={17} />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner side="bottom" align="end" sideOffset={6}>
          <Menu.Popup
            className="conversation-actions-menu"
            finalFocus={suppressFocusRestore ? false : undefined}
          >
            {onSelectWorkType === undefined ? null : (
              <Menu.SubmenuRoot>
                <Menu.SubmenuTrigger className="conversation-actions-menu-item">
                  <Pin aria-hidden="true" size={15} />
                  <span>Work type</span>
                  <ChevronRight
                    aria-hidden="true"
                    className="conversation-actions-menu-chevron"
                    size={14}
                  />
                </Menu.SubmenuTrigger>
                <Menu.Portal>
                  <Menu.Positioner side="right" align="start" sideOffset={4}>
                    <Menu.Popup className="conversation-actions-menu conversation-work-type-menu">
                      {workTypes.length === 0 ? (
                        <Menu.Item
                          className="conversation-actions-menu-item"
                          disabled
                        >
                          No work types available
                        </Menu.Item>
                      ) : (
                        workTypes.map((workType) => (
                          <Menu.Item
                            className="conversation-actions-menu-item conversation-work-type-option"
                            disabled={workTypePending}
                            key={workType.name}
                            onClick={() => {
                              onSelectWorkType(workType.name)
                            }}
                          >
                            {currentWorkType === workType.name ? (
                              <Check aria-hidden="true" size={14} />
                            ) : workType.persistent ? (
                              <Pin aria-hidden="true" size={14} />
                            ) : (
                              <span className="conversation-work-type-icon-space" />
                            )}
                            <span className="conversation-work-type-option-copy">
                              <span>{workType.name}</span>
                              {workType.persistent ? (
                                <small>Applies at the next hook</small>
                              ) : null}
                            </span>
                          </Menu.Item>
                        ))
                      )}
                      {currentWorkType === null ? null : (
                        <>
                          <Menu.Separator className="conversation-actions-menu-separator" />
                          <Menu.Item
                            className="conversation-actions-menu-item"
                            disabled={workTypePending}
                            onClick={() => {
                              onSelectWorkType(null)
                            }}
                          >
                            <X aria-hidden="true" size={14} />
                            <span>Clear role</span>
                          </Menu.Item>
                        </>
                      )}
                    </Menu.Popup>
                  </Menu.Positioner>
                </Menu.Portal>
              </Menu.SubmenuRoot>
            )}
            {onLater === undefined ? null : (
              <Menu.Item
                className="conversation-actions-menu-item"
                onClick={() => {
                  onLater()
                }}
              >
                <Clock3 aria-hidden="true" size={15} />
                <span>Later</span>
              </Menu.Item>
            )}
            {canRestart && onRestart !== undefined ? (
              <>
                <Menu.Separator className="conversation-actions-menu-separator" />
                <Menu.Item
                  className="conversation-actions-menu-item"
                  onClick={onRestart}
                >
                  <RotateCcw aria-hidden="true" size={15} />
                  <span>Restart session…</span>
                </Menu.Item>
                {onRestartWhenIdle === undefined ? null : (
                  <Menu.Item
                    className="conversation-actions-menu-item"
                    disabled={restartWhenIdlePending}
                    onClick={onRestartWhenIdle}
                  >
                    <Hourglass aria-hidden="true" size={15} />
                    <span>Restart when idle</span>
                  </Menu.Item>
                )}
              </>
            ) : null}
            {onClose !== undefined && (canRestart || onLater !== undefined) ? (
              <Menu.Separator className="conversation-actions-menu-separator" />
            ) : null}
            {onClose === undefined ? null : (
              <Menu.Item
                className="conversation-actions-menu-close"
                onClick={onClose}
              >
                <X aria-hidden="true" size={15} />
                <span>Close session…</span>
              </Menu.Item>
            )}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  )
}
