import { UpdateNotice } from '#components/update-notice'

export function AppWorkspaceUpdateNotice({
  isMobile,
  onDismiss,
  version,
}: {
  isMobile: boolean
  onDismiss: () => void
  version: string
}) {
  return (
    <UpdateNotice
      isMobile={isMobile}
      onDismiss={onDismiss}
      onReload={() => {
        window.location.reload()
      }}
      version={version}
    />
  )
}
