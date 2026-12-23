import type { NavFolds } from '#use-nav-folds'

export const noNavFolds: NavFolds = {
  collapsedRepositories: new Set(),
  collapsedParents: new Set(),
  expandedMores: new Set(),
  toggleRepository: () => undefined,
  toggleParent: () => undefined,
  toggleMore: () => undefined,
}
