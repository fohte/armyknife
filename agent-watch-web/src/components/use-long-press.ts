import { type MouseEvent, type PointerEvent, useEffect, useRef } from 'react'

// The gesture of the Inbox rows: a touch held for 500ms, or a contextmenu.
export function useLongPress<T>(
  onLongPress: ((target: T) => void) | undefined,
) {
  const press = useRef<{
    pointerId: number
    x: number
    y: number
    timeout: ReturnType<typeof setTimeout>
  } | null>(null)
  const suppressClick = useRef(false)

  function cancel(pointerId?: number) {
    const current = press.current
    if (
      current === null ||
      (pointerId !== undefined && current.pointerId !== pointerId)
    ) {
      return
    }
    clearTimeout(current.timeout)
    press.current = null
  }

  useEffect(
    () => () => {
      clearTimeout(press.current?.timeout)
    },
    [],
  )

  function handlers(target: T) {
    if (onLongPress === undefined) return {}
    const fire = () => {
      cancel()
      suppressClick.current = true
      onLongPress(target)
    }
    const end = (event: PointerEvent) => {
      cancel(event.pointerId)
    }
    return {
      onPointerDown(event: PointerEvent) {
        if (event.button !== 0) return
        cancel()
        // A second finger cancels, and the first one's release is no tap.
        suppressClick.current = !event.isPrimary
        if (!event.isPrimary || event.pointerType !== 'touch') return
        press.current = {
          pointerId: event.pointerId,
          x: event.clientX,
          y: event.clientY,
          timeout: setTimeout(fire, 500),
        }
      },
      onPointerMove(event: PointerEvent) {
        const start = press.current
        if (start === null || start.pointerId !== event.pointerId) return
        const deltaX = Math.abs(event.clientX - start.x)
        const deltaY = Math.abs(event.clientY - start.y)
        if (deltaX > 8 || (deltaY > 10 && deltaY > deltaX)) cancel()
      },
      onPointerUp: end,
      onPointerCancel: end,
      onContextMenu(event: MouseEvent) {
        event.preventDefault()
        fire()
      },
    }
  }

  // Whether the click ends a long press or a touch with two fingers, so that it
  // must do nothing.
  function consumeClick() {
    const suppressed = suppressClick.current
    suppressClick.current = false
    return suppressed
  }

  return { handlers, consumeClick }
}
