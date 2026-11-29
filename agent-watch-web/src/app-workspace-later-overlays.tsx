import { LaterMenu } from '#components/later-menu'
import { WaitPalette } from '#components/wait-palette'
import type { LaterPreset, LaterPresetTimes } from '#session-navigation'
import type { Session } from '#types'
import type { WaitPaletteState } from '#use-wait-palette'

type AppWorkspaceLaterOverlaysProps = {
  isMobile: boolean
  laterMutationPending: boolean
  laterSession: Session | undefined
  laterSubmissionInFlight: { current: boolean }
  laterTimes: LaterPresetTimes | null
  laterTimesError: boolean
  onBackNow: (sessionId: string) => void
  onCancel: () => void
  onOpenWaitPalette: (sessionId: string) => void
  onSelectLater: (sessionId: string, preset: LaterPreset) => void
  onSubmitWaitForTargets: (targets: readonly string[]) => void
  waitPalette: WaitPaletteState
  waitPaletteOpen: boolean
  waitPaletteSubmissionError: string | null
}

export function AppWorkspaceLaterOverlays({
  isMobile,
  laterMutationPending,
  laterSession,
  laterSubmissionInFlight,
  laterTimes,
  laterTimesError,
  onBackNow,
  onCancel,
  onOpenWaitPalette,
  onSelectLater,
  onSubmitWaitForTargets,
  waitPalette,
  waitPaletteOpen,
  waitPaletteSubmissionError,
}: AppWorkspaceLaterOverlaysProps) {
  if (laterSession === undefined) return null

  return waitPaletteOpen ? (
    <WaitPalette
      activeScope={waitPalette.activeScope}
      candidates={waitPalette.candidates}
      error={waitPalette.error ?? waitPaletteSubmissionError}
      isLoading={waitPalette.isLoading}
      isMobile={isMobile}
      isSubmitting={laterMutationPending}
      onCancel={onCancel}
      onQueryChange={waitPalette.setQuery}
      onRemoveCandidate={waitPalette.removeCandidate}
      onScopeChange={waitPalette.setActiveScope}
      onToggleCandidate={waitPalette.toggleCandidate}
      onWait={() => {
        onSubmitWaitForTargets(
          waitPalette.selectedCandidates.flatMap((candidate) =>
            candidate.reference === undefined ? [] : [candidate.reference],
          ),
        )
      }}
      query={waitPalette.query}
      recentCandidates={waitPalette.recentCandidates}
      relatedCandidates={waitPalette.relatedCandidates}
      selectedCandidates={waitPalette.selectedCandidates}
      sessionTask={waitPalette.sessionTask}
      sessionTitle={waitPalette.sessionTitle}
      showTaskRecoveryActions={false}
    />
  ) : (
    <LaterMenu
      isLater={laterSession.category === 'later'}
      isMobile={isMobile}
      isSubmitting={laterMutationPending}
      laterTimes={laterTimes}
      laterTimesError={laterTimesError}
      onBackNow={() => {
        onBackNow(laterSession.id)
      }}
      onClose={() => {
        if (!laterSubmissionInFlight.current) onCancel()
      }}
      onOpenWaitPalette={() => {
        onOpenWaitPalette(laterSession.id)
      }}
      onSelect={(preset) => {
        onSelectLater(laterSession.id, preset)
      }}
      sessionTitle={laterSession.title}
    />
  )
}
