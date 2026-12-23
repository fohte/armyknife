import type { NavFolds } from '#use-nav-folds'

export const noNavFolds: NavFolds = {
  collapsedRepositories: new Set(),
  parentFolds: new Map(),
  expandedMores: new Set(),
  toggleRepository: () => undefined,
  setParentCollapsed: () => undefined,
  toggleMore: () => undefined,
}
