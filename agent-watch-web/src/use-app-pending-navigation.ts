import { useAppSessionNavigationEffects } from '#use-app-session-navigation-effects'
import { useOpenDraftNavigation } from '#use-open-draft-navigation'
import { usePendingMergeRetryNavigation } from '#use-pending-merge-retry-navigation'

type UseAppPendingNavigationOptions = Parameters<
  typeof useAppSessionNavigationEffects
>[0] &
  Parameters<typeof useOpenDraftNavigation>[0] &
  Parameters<typeof usePendingMergeRetryNavigation>[0]

export function useAppPendingNavigation(
  options: UseAppPendingNavigationOptions,
) {
  useAppSessionNavigationEffects(options)
  usePendingMergeRetryNavigation(options)
  useOpenDraftNavigation(options)
}
