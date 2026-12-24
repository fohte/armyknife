import { useEffect, useSyncExternalStore } from 'react'

import { requestJson } from '#api-requests'

let shellCommands: ReadonlySet<string> | null = null
let loading = false
const listeners = new Set<() => void>()

function isShellCommandsResponse(
  value: unknown,
): value is { commands: string[] } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'commands' in value &&
    Array.isArray(value.commands) &&
    value.commands.every((command) => typeof command === 'string')
  )
}

export const currentShellCommands = () => shellCommands

// Read once for the page. A failed read is tried again by the next block shown.
export function loadShellCommands() {
  if (shellCommands !== null || loading) return
  loading = true
  void requestJson('/api/shell-commands', isShellCommandsResponse).match(
    (body) => {
      loading = false
      shellCommands = new Set(body.commands)
      listeners.forEach((listener) => {
        listener()
      })
    },
    (error) => {
      loading = false
      console.warn('Failed to read the list of shell commands', error)
    },
  )
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export function useShellCommands(needed: boolean) {
  useEffect(() => {
    if (needed) loadShellCommands()
  }, [needed])
  return useSyncExternalStore(
    subscribe,
    () => shellCommands,
    () => null,
  )
}
