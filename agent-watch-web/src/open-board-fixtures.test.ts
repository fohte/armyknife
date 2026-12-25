import { act } from 'react'

// Enters the Board through the browser history, which keeps the selected session.
export function openBoard() {
  const url = new URL(window.location.href)
  url.searchParams.delete('message')
  url.searchParams.delete('screen')
  url.searchParams.delete('newSession')
  url.searchParams.set('view', 'board')
  act(() => {
    window.history.pushState(null, '', url)
    window.dispatchEvent(new PopStateEvent('popstate'))
  })
}
