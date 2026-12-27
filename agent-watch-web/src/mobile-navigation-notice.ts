export function mobileNavigationNotice(
  activityFailed: boolean,
  starredSessionReplied: boolean,
) {
  if (activityFailed) {
    return {
      label: 'Open navigation, Activity has a failure',
      mark: 'failure' as const,
    }
  }
  if (starredSessionReplied) {
    return {
      label: 'Open navigation, a starred session replied',
      mark: 'replied' as const,
    }
  }
  return { label: 'Open navigation', mark: undefined }
}
