import { Menu } from '@base-ui/react/menu'
import { Clock3, Ellipsis, Hourglass, RotateCcw, X } from 'lucide-react'
import type { Ref } from 'react'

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
