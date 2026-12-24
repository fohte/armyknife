import '#components/session-info-edge.css'

import {
  type KeyboardEvent,
  type PointerEvent,
  useId,
  useRef,
  useState,
} from 'react'

import { SESSION_INFO_MIN_WIDTH } from '#session-info-layout'

// What a pinned column leaves to the conversation.
const MIN_CONVERSATION_WIDTH = 480
// How far the pointer travels before a press counts as a drag.
const DRAG_THRESHOLD = 3

// The line on the left of the session info column. A drag or the arrow keys
// resize the column, and a press pins or unpins it when `pinnable`.
export function SessionInfoEdge({
  docked,
  pinnable,
  hover = false,
  onPinnedChange,
  onWidthChange,
  onDraggingChange,
}: {
  docked: boolean
  pinnable: boolean
  // Stands for the pointer resting on the line.
  hover?: boolean | undefined
  onPinnedChange: (pinned: boolean) => void
  onWidthChange: (width: number) => void
  onDraggingChange: (dragging: boolean) => void
}) {
  const [hovered, setHovered] = useState(false)
  const [focused, setFocused] = useState(false)
  // Null places the guide at the middle of the column.
  const [tipTop, setTipTop] = useState<number | null>(null)
  const dragRef = useRef<{
    pointerId: number
    x: number
    width: number
  } | null>(null)
  const draggedRef = useRef(false)
  const tipId = useId()
  const active = hover || hovered || focused

  const columnWidth = (edge: HTMLElement) =>
    edge.parentElement?.getBoundingClientRect().width ?? 0

  const resize = (edge: HTMLElement, width: number) => {
    const rowWidth =
      edge.closest('.session-view-panel-stack-row')?.getBoundingClientRect()
        .width ?? Number.POSITIVE_INFINITY
    const next = Math.round(
      Math.max(
        SESSION_INFO_MIN_WIDTH,
        Math.min(width, rowWidth - (docked ? MIN_CONVERSATION_WIDTH : 0)),
      ),
    )
    // A width that does not fit stays saved until it is really changed.
    if (next !== Math.round(columnWidth(edge))) onWidthChange(next)
  }

  const onKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    draggedRef.current = false
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
    event.preventDefault()
    const step = event.shiftKey ? 40 : 10
    resize(
      event.currentTarget,
      columnWidth(event.currentTarget) +
        (event.key === 'ArrowLeft' ? step : -step),
    )
  }

  const onPointerDown = (event: PointerEvent<HTMLButtonElement>) => {
    if (event.button !== 0) return
    // Keeps the focus where it is, such as in the reply.
    event.preventDefault()
    event.currentTarget.setPointerCapture(event.pointerId)
    draggedRef.current = false
    dragRef.current = {
      pointerId: event.pointerId,
      x: event.clientX,
      width: columnWidth(event.currentTarget),
    }
    onDraggingChange(true)
  }

  const onPointerMove = (event: PointerEvent<HTMLButtonElement>) => {
    const column = event.currentTarget.parentElement
    setTipTop(event.clientY - (column?.getBoundingClientRect().top ?? 0))
    const drag = dragRef.current
    if (drag?.pointerId !== event.pointerId) return
    const moved = drag.x - event.clientX
    if (!draggedRef.current && Math.abs(moved) < DRAG_THRESHOLD) return
    draggedRef.current = true
    resize(event.currentTarget, drag.width + moved)
  }

  const stopDrag = () => {
    dragRef.current = null
    onDraggingChange(false)
  }

  return (
    <>
      <button
        type="button"
        className="session-info-edge"
        aria-label={
          !pinnable
            ? 'Resize session info'
            : docked
              ? 'Hide session info'
              : 'Keep session info open'
        }
        aria-pressed={pinnable ? docked : undefined}
        aria-describedby={active ? tipId : undefined}
        data-active={active || undefined}
        onClick={() => {
          if (pinnable && !draggedRef.current) onPinnedChange(!docked)
          // A screen reader can click without a pointer or key event first.
          draggedRef.current = false
        }}
        onKeyDown={onKeyDown}
        onFocus={(event) => {
          if (!event.currentTarget.matches(':focus-visible')) return
          setTipTop(null)
          setFocused(true)
        }}
        onBlur={() => {
          setFocused(false)
        }}
        onPointerEnter={(event) => {
          if (event.pointerType !== 'touch') setHovered(true)
        }}
        onPointerLeave={() => {
          setHovered(false)
        }}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={stopDrag}
        onPointerCancel={stopDrag}
        onLostPointerCapture={stopDrag}
      />
      {active ? (
        <span
          id={tipId}
          role="tooltip"
          className="session-info-edge-tip"
          style={tipTop === null ? undefined : { top: `${String(tipTop)}px` }}
        >
          {!pinnable
            ? 'Drag to resize'
            : `${docked ? 'Click to hide' : 'Click to keep open'} · Drag to resize`}
        </span>
      ) : null}
    </>
  )
}
