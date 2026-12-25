import { useSyncExternalStore } from 'react'

const hasFocus = () =>
  document.activeElement?.matches('.inbox-item-pane textarea') === true

// Whether a press that started while typing still lasts. It takes the focus
// from the field before its click reaches the button.
let pressing = false

const isTyping = () => pressing || hasFocus()

function subscribe(onChange: () => void) {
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
  document.addEventListener('mousedown', press, true)
  document.addEventListener('mouseup', release, true)
  document.addEventListener('focusout', leave, true)
  return () => {
    pressing = false
    document.removeEventListener('mousedown', press, true)
    document.removeEventListener('mouseup', release, true)
    document.removeEventListener('focusout', leave, true)
  }
}

// Whether a text field of the Inbox item is being typed in. Swapping the item
// then would send the next keys to another one.
export function useTypingInItem() {
  return useSyncExternalStore(subscribe, isTyping)
}
