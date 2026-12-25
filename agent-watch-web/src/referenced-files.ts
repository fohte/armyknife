import { createContext } from 'react'

import type { FileReference } from '#file-reference'
import { createReferenceStore, type ReferenceEntry } from '#reference-store'
import { requestGetJson, requestPostJson } from '#session-operation-http'

type RequestedFile = { session_id: string; path: string }

// Neither a session ID nor a path contains NUL.
export function fileKey(sessionId: string, path: string) {
  return `${sessionId}\0${path}`
}

function requestedFile(key: string): RequestedFile {
  const separator = key.indexOf('\0')
  return {
    session_id: key.slice(0, separator),
    path: key.slice(separator + 1),
  }
}

function isRequestedFile(value: unknown): value is RequestedFile {
  return (
    typeof value === 'object' &&
    value !== null &&
    'session_id' in value &&
    typeof value.session_id === 'string' &&
    'path' in value &&
    typeof value.path === 'string'
  )
}

// `relative_path` is the path from the root of the repository, for a file that
// was requested by its absolute path.
type FoundFile = RequestedFile & { relative_path?: string }

function isFoundFile(value: unknown): value is FoundFile {
  return (
    isRequestedFile(value) &&
    (!('relative_path' in value) || typeof value.relative_path === 'string')
  )
}

function isFilesResponse(value: unknown): value is { files: FoundFile[] } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'files' in value &&
    Array.isArray(value.files) &&
    value.files.every(isFoundFile)
  )
}

function isContentResponse(
  value: unknown,
): value is { content: string | null } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'content' in value &&
    (value.content === null || typeof value.content === 'string')
  )
}

function createFileContentStore() {
  const entries = new Map<string, ReferenceEntry<string>>()
  const listeners = new Set<() => void>()
  const pending = new Set<string>()

  const set = (key: string, entry: ReferenceEntry<string>) => {
    entries.set(key, entry)
    for (const listener of listeners) listener()
  }

  return {
    // Asks for the content again each time, while what has arrived stays shown.
    load: (key: string) => {
      if (pending.has(key)) return
      pending.add(key)
      const status = entries.get(key)?.status
      if (status === undefined || status === 'failed') {
        set(key, { status: 'loading' })
      }
      const query = new URLSearchParams(requestedFile(key)).toString()
      void requestGetJson(
        `/api/references/file?${query}`,
        isContentResponse,
      ).match(
        ({ content }) => {
          pending.delete(key)
          set(
            key,
            content === null
              ? { status: 'missing' }
              : { status: 'found', value: content },
          )
        },
        () => {
          pending.delete(key)
          if (entries.get(key)?.status !== 'found') {
            set(key, { status: 'failed' })
          }
        },
      )
    },
    get: (key: string) => entries.get(key),
    subscribe: (listener: () => void) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
  }
}

export type ReferencedFiles = ReturnType<typeof createReferencedFiles>

export function createReferencedFiles() {
  // Which paths name a file, and so are shown as links, with the path to show.
  const lookup = createReferenceStore<string>({
    lookUp: (keys) =>
      requestPostJson('/api/references', isFilesResponse, {
        payload: { files: keys.map(requestedFile) },
      }).map(
        ({ files }) =>
          new Map(
            files.map(({ session_id, path, relative_path }) => [
              fileKey(session_id, path),
              relative_path ?? path,
            ]),
          ),
      ),
  })

  return {
    lookup,
    // Also asks again about a path that was not found, as the file can have
    // been created since.
    request: (key: string) => {
      const status = lookup.get(key)?.status
      if (status === 'missing' || status === 'failed') lookup.forget([key])
      lookup.request([key])
    },
    contents: createFileContentStore(),
  }
}

// Null outside the app, where paths stay as code.
export const ReferencedFilesContext = createContext<ReferencedFiles | null>(
  null,
)

// Set around a message of a conversation.
export const FileScopeContext = createContext<{
  // The session whose repository the paths in the message name files in.
  sessionId: string
  // The reference whose excerpt is open under the message.
  openText: string | null
  // Opens the excerpt of a reference under the message, or closes it.
  show: (reference: FileReference | null) => void
} | null>(null)
