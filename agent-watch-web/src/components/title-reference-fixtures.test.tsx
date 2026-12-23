import type { ReactNode } from 'react'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import {
  createReferencedItemStores,
  type ReferencedGithubItem,
  ReferencedItemsContext,
  type ReferencedTask,
} from '#referenced-items'

// A card title with inline code, both kinds of reference and an ordinary link.
export const titleWithReferences =
  '`retry()` limit: https://github.com/sample-org/example-service/pull/2061 or tq-2048, see [the guide](https://example.test/guide)'

const task: ReferencedTask = {
  number: 2048,
  title: 'Pass the retry limit through the config',
  state: 'todo',
  priority: 2,
  labels: ['notify'],
}

const pullRequest: ReferencedGithubItem = {
  reference: 'sample-org/example-service#2061',
  title: 'Move notification retries into retry()',
  kind: 'pull_request',
  state: 'open',
}

// Each answer is one object for every read: a new one each time would render
// forever.
function createItems() {
  const stores = createReferencedItemStores()
  const taskEntry = { status: 'found' as const, value: task }
  const githubEntry = { status: 'found' as const, value: pullRequest }
  const taskKeys = new Set([String(task.number)])
  const githubKeys = new Set([pullRequest.reference])
  const nothing = () => undefined
  return {
    ...stores,
    tasks: {
      ...stores.tasks,
      get: () => taskEntry,
      linkableKeys: () => taskKeys,
      request: nothing,
      retry: nothing,
    },
    github: {
      ...stores.github,
      get: () => githubEntry,
      linkableKeys: () => githubKeys,
      request: nothing,
      retry: nothing,
    },
  }
}

const items = createItems()

// Stands in for what the stores know about the references in the title.
export function TitleReferences({ children }: { children: ReactNode }) {
  return (
    <ReferencedItemsContext.Provider value={items}>
      <MarkdownSessionLinksProvider sessions={[]}>
        {children}
      </MarkdownSessionLinksProvider>
    </ReferencedItemsContext.Provider>
  )
}
