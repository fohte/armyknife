import { useEffect, useRef, useState } from 'react'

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
  onCloseWaitPalette: () => void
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
  onCloseWaitPalette,
  onOpenWaitPalette,
  onSelectLater,
  onSubmitWaitForTargets,
  waitPalette,
  waitPaletteOpen,
  waitPaletteSubmissionError,
}: AppWorkspaceLaterOverlaysProps) {
  const waitPaletteTriggerRef = useRef<HTMLButtonElement>(null)
  const waitPaletteWasOpen = useRef(false)
  const [activeCandidateId, setActiveCandidateId] = useState<string | null>(
    null,
  )
  const waitPaletteErrors = [
    waitPalette.error,
    waitPaletteSubmissionError,
  ].filter((message): message is string => message !== null)

  useEffect(() => {
    if (waitPaletteOpen) {
      if (!waitPaletteWasOpen.current) setActiveCandidateId(null)
      waitPaletteWasOpen.current = true
      return
    }
    if (!waitPaletteWasOpen.current) return
    waitPaletteWasOpen.current = false
    waitPaletteTriggerRef.current?.focus()
  }, [waitPaletteOpen])

  if (laterSession === undefined) return null

  return waitPaletteOpen ? (
    <WaitPalette
      activeScope={waitPalette.activeScope}
      activeCandidateId={activeCandidateId}
      candidates={waitPalette.candidates}
      errors={waitPaletteErrors}
      isLoading={waitPalette.isLoading}
      isMobile={isMobile}
      isSubmitting={laterMutationPending}
      onActiveCandidateChange={setActiveCandidateId}
      onCancel={onCloseWaitPalette}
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
      waitPaletteTriggerRef={waitPaletteTriggerRef}
      onSelect={(preset) => {
        onSelectLater(laterSession.id, preset)
      }}
      sessionTitle={laterSession.title}
    />
  )
}
