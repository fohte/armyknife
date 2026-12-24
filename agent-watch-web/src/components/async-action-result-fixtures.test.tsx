import type { Decorator } from '@storybook/react-vite'

import type { AsyncActionResult } from '#async-action-model'
import {
  createReferencedItemStores,
  type ReferencedGithubItem,
  ReferencedItemsContext,
} from '#referenced-items'

export const resultIssue: ReferencedGithubItem = {
  reference: 'sample-org/example-service#412',
  title: 'Delivery stops after the third retry',
  kind: 'issue',
  state: 'open',
}

export const resultPullRequest: ReferencedGithubItem = {
  reference: 'sample-org/example-service#2058',
  title: 'Make the retry limit configurable',
  kind: 'pull_request',
  state: 'open',
}

export function resultFor(
  did: string,
  item: ReferencedGithubItem,
): AsyncActionResult {
  const path = item.kind === 'issue' ? '/issues/' : '/pull/'
  return {
    did,
    reference: item.reference,
    url: `https://github.com/${item.reference.replace('#', path)}`,
  }
}

// Stands in for what the store knows about the item the result links to.
export function withGithubItem(item?: ReferencedGithubItem): Decorator {
  return function GithubItem(Story) {
    const stores = createReferencedItemStores()
    const lookup =
      item === undefined
        ? ({ status: 'failed' } as const)
        : ({ status: 'found', value: item } as const)
    return (
      <ReferencedItemsContext.Provider
        value={{
          ...stores,
          github: {
            ...stores.github,
            get: () => lookup,
            request: () => undefined,
          },
        }}
      >
        <Story />
      </ReferencedItemsContext.Provider>
    )
  }
}
