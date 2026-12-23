import type { NavFolds } from '#use-nav-folds'

export const noNavFolds: NavFolds = {
  collapsedRepositories: new Set(),
  collapsedParents: new Set(),
  expandedMores: new Set(),
  expandedDelegates: new Set(),
  toggleRepository: () => undefined,
  toggleParent: () => undefined,
  toggleMore: () => undefined,
  toggleDelegates: () => undefined,
}
