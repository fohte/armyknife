import type { NavFolds } from '#use-nav-folds'

export const noNavFolds: NavFolds = {
  collapsedRepositories: new Set(),
  parentFolds: new Map(),
  toggleRepository: () => undefined,
  setParentCollapsed: () => undefined,
}
