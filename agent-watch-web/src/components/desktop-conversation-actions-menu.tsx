import '#components/conversation-actions-positioner.css'
import '#components/work-type-menu.css'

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

import { PersistentWorkTypeStatus } from '#components/persistent-work-type-status'
import type { WorkTypeOption, WorkTypeStatus } from '#work-type-api'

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
  repository?: string | undefined
  currentWorkType?: string | null
  workTypeStatus?: WorkTypeStatus | null
  skillModifiedAt?: string | null
  workTypeMenuOpen?: boolean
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
  repository = 'this repository',
  currentWorkType = null,
  workTypeStatus = null,
  skillModifiedAt = null,
  workTypeMenuOpen,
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
        <Menu.Positioner
          className="conversation-actions-positioner"
          side="bottom"
          align="end"
          sideOffset={6}
        >
          <Menu.Popup
            className="conversation-actions-menu"
            finalFocus={suppressFocusRestore ? false : undefined}
          >
            {onSelectWorkType === undefined ? null : (
              <Menu.SubmenuRoot open={workTypeMenuOpen}>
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
                  <Menu.Positioner
                    className="conversation-actions-positioner"
                    side="right"
                    align="start"
                    sideOffset={4}
                  >
                    <Menu.Popup className="conversation-actions-menu conversation-work-type-menu">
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
                                <Menu.Item
                                  aria-checked={
                                    currentWorkType === workType.name
                                  }
                                  className="conversation-actions-menu-item conversation-work-type-option"
                                  disabled={workTypePending}
                                  key={workType.name}
                                  role="menuitemradio"
                                  onClick={() => {
                                    onSelectWorkType(workType.name)
                                  }}
                                >
                                  {currentWorkType === workType.name ? (
                                    <Check aria-hidden="true" size={14} />
                                  ) : (
                                    <span className="conversation-work-type-icon-space" />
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
                                </Menu.Item>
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
                            <Menu.Item
                              className="conversation-actions-menu-item conversation-work-type-clear"
                              disabled={workTypePending}
                              onClick={() => {
                                onSelectWorkType(null)
                              }}
                            >
                              <X aria-hidden="true" size={14} />
                              <span>Clear role</span>
                            </Menu.Item>
                          )}
                        </div>
                      ) : null}
                    </Menu.Popup>
                  </Menu.Positioner>
                </Menu.Portal>
              </Menu.SubmenuRoot>
            )}
            {onLater === undefined ? null : (
              <>
                {onSelectWorkType === undefined ? null : (
                  <Menu.Separator className="conversation-actions-menu-separator" />
                )}
                <Menu.Item
                  className="conversation-actions-menu-item"
                  onClick={() => {
                    onLater()
                  }}
                >
                  <Clock3 aria-hidden="true" size={15} />
                  <span>Later</span>
                </Menu.Item>
              </>
            )}
            {canRestart && onRestart !== undefined ? (
              <>
                {onSelectWorkType === undefined &&
                onLater === undefined ? null : (
                  <Menu.Separator className="conversation-actions-menu-separator" />
                )}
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
            {onClose !== undefined &&
            (onSelectWorkType !== undefined ||
              canRestart ||
              onLater !== undefined) ? (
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
