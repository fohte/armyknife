import { useSyncExternalStore } from 'react'

const hasFocus = () =>
  document.activeElement?.matches('.inbox-item-pane textarea') === true

// Whether a press that started while typing still lasts. It takes the focus
// from the field before its click reaches the button.
let pressing = false

// Inputs into the item's fields, and how many of them preceded the latest send
// that succeeded.
let inputs = 0
let sentInputs = 0

export const countItemInputs = () => inputs

// Takes the count read when the operation was sent, so that what is typed while
// its result is awaited still counts as typed after it.
export function markItemInputsSent(count: number) {
  sentInputs = Math.max(sentInputs, count)
}

// The content of a settled item whose keyboard a tap closed. The item is kept
// as if typed in while this is shown, so that what the tap opened stays.
let held: Element | null = null

export function holdItem(shown: Element | null) {
  held = shown
}

export function releaseItem() {
  held = null
}

function readTyping() {
  if (!pressing && !hasFocus() && held?.isConnected !== true) return 'none'
  return inputs > sentInputs ? 'typed' : 'focused'
}

function subscribe(onChange: () => void) {
  const input = () => {
    if (hasFocus()) inputs += 1
  }
  const press = () => {
    pressing = hasFocus()
  }
  // A task later, when the click of the press has run.
  const release = () => {
    window.setTimeout(() => {
      pressing = false
      onChange()
    })
  }
  // A task later, when the focus has reached the field it moves to.
  const leave = () => {
    window.setTimeout(onChange)
  }
  // Typing again keeps the item by itself.
  const enter = () => {
    if (hasFocus()) releaseItem()
  }
  document.addEventListener('input', input, true)
  document.addEventListener('mousedown', press, true)
  document.addEventListener('mouseup', release, true)
  document.addEventListener('focusin', enter, true)
  document.addEventListener('focusout', leave, true)
  return () => {
    pressing = false
    releaseItem()
    document.removeEventListener('input', input, true)
    document.removeEventListener('mousedown', press, true)
    document.removeEventListener('mouseup', release, true)
    document.removeEventListener('focusin', enter, true)
    document.removeEventListener('focusout', leave, true)
  }
}

// Whether the Inbox item is in use (`none` if not): a text field of it has the
// focus, or had it as a press still lasting began, or the item is held
// (`holdItem`). If so, `typed` says it was typed in since the latest successful
// send. Swapping it then would send the next keys to another item, or take away
// what a tap opened.
export function useTypingInItem() {
  return useSyncExternalStore(subscribe, readTyping)
}
