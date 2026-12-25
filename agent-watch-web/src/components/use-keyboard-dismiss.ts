import {
  type MouseEvent,
  type PointerEvent,
  type TouchEvent,
  useRef,
} from 'react'

import {
  cardBodyOf,
  keepFieldFocused,
} from '#components/use-pending-cards-layout'
import { isEditableElement } from '#mobile-layout'
import { holdItem } from '#use-typing-in-item'

// Where a downward swipe scrolls until the finger reaches the reply box, and
// where a tap closes the keyboard.
const CONVERSATION =
  '.conversation-timeline-area, .pending-cards, .inbox-item-pane-scroll'
const LONG_PRESS_MS = 400
// A finger that is being held still moves this much.
const TOUCH_SLOP_PX = 4
const FIELD_SWIPE_PX = 10

const dismissTaps = new WeakSet<Event>()

// Whether a click is a tap that closes the keyboard, which must not also open
// something that a tap on plain text opens.
export function isKeyboardDismissTap(click: Event) {
  return dismissTaps.has(click)
}

type Swipe = {
  field: HTMLElement
  target: Element
  // What the swipe started in, out of the reply box and the typed field.
  box: Element | null
  x: number
  y: number
  time: number
  moved: boolean
  selection: string
  // Set once it has closed the keyboard.
  closed: boolean
}

function typedField(pane: Element): HTMLElement | null {
  const field = document.activeElement
  return isEditableElement(field) &&
    pane.contains(field) &&
    field.closest(`${CONVERSATION}, .conversation-composer`) !== null
    ? field
    : null
}

function selectionOf(field: HTMLElement): string {
  return field instanceof HTMLTextAreaElement ||
    field instanceof HTMLInputElement
    ? `${String(field.selectionStart)}:${String(field.selectionEnd)}`
    : ''
}

function isSelecting(field: HTMLElement): boolean {
  return (
    window.getSelection()?.isCollapsed === false ||
    ((field instanceof HTMLTextAreaElement ||
      field instanceof HTMLInputElement) &&
      field.selectionStart !== field.selectionEnd)
  )
}

function canScrollUp(target: Element, box: Element): boolean {
  for (
    let element: Element | null = target;
    element !== null;
    element = element.parentElement
  ) {
    if (element.scrollTop > 0) return true
    if (element === box) break
  }
  return false
}

// The reply box, or the bottom of the pane, where the keyboard starts.
function keyboardEdge(pane: Element): number {
  const reply = pane.querySelector('.conversation-composer')
  return reply !== null && reply.getClientRects().length > 0
    ? reply.getBoundingClientRect().top
    : pane.getBoundingClientRect().bottom
}

// Closes the phone keyboard by a downward swipe or a tap, to be spread on the
// pane that holds both the conversation and the reply box.
export function useKeyboardDismiss(isMobile: boolean) {
  const swipeRef = useRef<Swipe | null>(null)
  // The field that was typed in as a finger came down.
  const tappedRef = useRef<HTMLElement | null>(null)

  if (!isMobile) return {}

  const dismissedBy = (event: MouseEvent): HTMLElement | null => {
    const field = tappedRef.current
    const target = event.target
    return field !== null &&
      target instanceof Element &&
      target.closest(CONVERSATION) !== null &&
      (field.closest('.pending-card-item') ?? cardBodyOf(field))?.contains(
        target,
      ) !== true
      ? field
      : null
  }

  return {
    onTouchStart(event: TouchEvent) {
      swipeRef.current = null
      const touch = event.touches[0]
      const target = event.target
      const field = typedField(event.currentTarget)
      if (
        event.touches.length !== 1 ||
        touch === undefined ||
        field === null ||
        !(target instanceof Element) ||
        target.closest('.composer-skill-suggestions') !== null
      ) {
        return
      }
      const box =
        target.closest('.conversation-composer') ??
        (field.contains(target) ? field : null)
      if (box === null && target.closest(CONVERSATION) === null) return
      swipeRef.current = {
        field,
        target,
        box,
        x: touch.clientX,
        y: touch.clientY,
        time: event.timeStamp,
        moved: false,
        selection: selectionOf(field),
        closed: false,
      }
    },
    onTouchMove(event: TouchEvent) {
      const swipe = swipeRef.current
      const touch = event.touches[0]
      if (swipe === null || swipe.closed || touch === undefined) return
      const dx = touch.clientX - swipe.x
      const dy = touch.clientY - swipe.y
      const longPressed =
        !swipe.moved && event.timeStamp - swipe.time >= LONG_PRESS_MS
      if (
        longPressed ||
        selectionOf(swipe.field) !== swipe.selection ||
        isSelecting(swipe.field)
      ) {
        swipeRef.current = null
        return
      }
      swipe.moved ||= Math.hypot(dx, dy) > TOUCH_SLOP_PX

      if (swipe.box !== null && canScrollUp(swipe.target, swipe.box)) {
        // Only what moves after the text reaches its top counts.
        swipe.x = touch.clientX
        swipe.y = touch.clientY
        return
      }
      const reached =
        swipe.box === null
          ? touch.clientY >= keyboardEdge(event.currentTarget)
          : dy >= FIELD_SWIPE_PX
      if (!reached || dy <= Math.abs(dx)) return
      swipe.closed = true
      swipe.field.blur()
    },
    onTouchEnd(event: TouchEvent) {
      // A short swipe still ends in a click, which would press what is under
      // the finger.
      if (swipeRef.current?.closed === true) event.preventDefault()
    },
    onPointerDownCapture(event: PointerEvent) {
      tappedRef.current =
        event.pointerType === 'mouse' ? null : typedField(event.currentTarget)
    },
    onMouseDown(event: MouseEvent) {
      // Losing the focus now would move what is being tapped.
      if (dismissedBy(event) !== null) keepFieldFocused(event)
    },
    onClickCapture(event: MouseEvent) {
      const field = dismissedBy(event)
      // The press on another field has moved the focus to it already.
      if (field === null || document.activeElement !== field) return
      dismissTaps.add(event.nativeEvent)
      // A settled item is swapped once nothing in it has the focus, which would
      // take away what the tap opens in it.
      if (event.currentTarget.matches('[data-settled]')) {
        holdItem(event.currentTarget.querySelector('.inbox-item-pane-scroll'))
      }
      // Before what the tap does: what it opens gives the focus back, once
      // closed, to whatever has it now.
      field.blur()
    },
  }
}
