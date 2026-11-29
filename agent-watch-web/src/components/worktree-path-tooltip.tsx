import '#components/worktree-path-tooltip.css'

import { Tooltip } from '@base-ui/react/tooltip'
import { type ReactNode, useEffect, useRef, useState } from 'react'

export function WorktreePathTooltip({
  children,
  path,
  repository,
  branch,
  open,
}: {
  children: ReactNode
  path: string | null | undefined
  repository: string
  branch: string
  open?: boolean | undefined
}) {
  const [internalOpen, setInternalOpen] = useState(false)
  const longPressTimer = useRef<number | null>(null)
  const pointerStart = useRef<{
    x: number
    y: number
    pointerId: number
  } | null>(null)
  const lastPointerType = useRef<string | null>(null)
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
    if (longPressTimer.current !== null) {
      window.clearTimeout(longPressTimer.current)
    }
    longPressTimer.current = null
    pointerStart.current = null
  }

  return (
    <Tooltip.Root
      open={isOpen}
      onOpenChange={(nextOpen, eventDetails) => {
        if (
          open === undefined &&
          (!nextOpen ||
            eventDetails.reason !== 'trigger-focus' ||
            eventDetails.trigger?.matches(':focus-visible') === true)
        ) {
          setInternalOpen(nextOpen)
        }
      }}
    >
      <Tooltip.Trigger
        delay={200}
        closeOnClick={false}
        render={
          <span
            className="conversation-worktree-path-trigger"
            tabIndex={0}
            onFocus={(event) => {
              if (
                open === undefined &&
                event.currentTarget.matches(':focus-visible')
              ) {
                setInternalOpen(true)
              }
            }}
            onBlur={() => {
              if (open === undefined) setInternalOpen(false)
            }}
            onPointerDown={(event) => {
              lastPointerType.current = event.pointerType
              if (event.pointerType !== 'touch' || open !== undefined) return
              cancelLongPress()
              pointerStart.current = {
                x: event.clientX,
                y: event.clientY,
                pointerId: event.pointerId,
              }
              longPressTimer.current = window.setTimeout(() => {
                setInternalOpen(true)
                longPressTimer.current = null
              }, 500)
            }}
            onPointerMove={(event) => {
              const start = pointerStart.current
              if (
                start === null ||
                event.pointerType !== 'touch' ||
                start.pointerId !== event.pointerId
              ) {
                return
              }
              if (
                Math.hypot(event.clientX - start.x, event.clientY - start.y) >=
                10
              ) {
                cancelLongPress()
              }
            }}
            onPointerUp={cancelLongPress}
            onPointerCancel={cancelLongPress}
            onPointerLeave={cancelLongPress}
            onContextMenu={(event) => {
              if (lastPointerType.current === 'touch') event.preventDefault()
              lastPointerType.current = null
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
            <span>
              {repository} · {branch}
            </span>
            <span>{path}</span>
          </Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  )
}
