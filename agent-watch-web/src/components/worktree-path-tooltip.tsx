import '#components/worktree-path-tooltip.css'

import { Tooltip } from '@base-ui/react/tooltip'
import { type ReactNode, useEffect, useRef, useState } from 'react'

export function WorktreePathTooltip({
  children,
  path,
  open,
}: {
  children: ReactNode
  path: string | null | undefined
  open?: boolean | undefined
}) {
  const [internalOpen, setInternalOpen] = useState(false)
  const longPressTimer = useRef<number | null>(null)
  const isOpen = open ?? internalOpen
  useEffect(
    () => () => {
      if (longPressTimer.current !== null) {
        window.clearTimeout(longPressTimer.current)
      }
    },
    [],
  )
  if (path == null) return children

  const cancelLongPress = () => {
    if (longPressTimer.current === null) return
    window.clearTimeout(longPressTimer.current)
    longPressTimer.current = null
  }

  return (
    <Tooltip.Root
      open={isOpen}
      onOpenChange={(nextOpen) => {
        if (open === undefined) setInternalOpen(nextOpen)
      }}
    >
      <Tooltip.Trigger
        delay={200}
        closeOnClick={false}
        render={
          <span
            className="conversation-worktree-path-trigger"
            tabIndex={0}
            onPointerDown={(event) => {
              if (event.pointerType !== 'touch' || open !== undefined) return
              cancelLongPress()
              longPressTimer.current = window.setTimeout(() => {
                setInternalOpen(true)
                longPressTimer.current = null
              }, 500)
            }}
            onPointerUp={cancelLongPress}
            onPointerCancel={cancelLongPress}
            onPointerLeave={cancelLongPress}
            onContextMenu={(event) => {
              event.preventDefault()
            }}
          />
        }
      >
        {children}
      </Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Positioner
          className="conversation-worktree-path-positioner"
          sideOffset={6}
        >
          <Tooltip.Popup className="conversation-worktree-path-popup">
            {path}
          </Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  )
}
