import { FileDropIndicator } from '#components/file-drop-indicator'
import { useFileDrop } from '#components/use-file-drop'
import type { NewSessionState } from '#use-new-session'

export function useNewSessionFileDrop(
  state: NewSessionState,
  {
    isMobile,
    launchPending,
    fileDropActive,
  }: { isMobile: boolean; launchPending: boolean; fileDropActive: boolean },
) {
  const { isFileDragActive, ...fileDropHandlers } = useFileDrop(
    state.addAttachments,
    !isMobile && !launchPending && !state.isPreparingLaunch,
  )
  const dropIndicator =
    fileDropActive || isFileDragActive ? (
      <FileDropIndicator
        className="new-session-drop-target"
        label="Drop images to attach to the first message"
        variant="conversation"
      />
    ) : null
  return { dropIndicator, fileDropHandlers }
}
