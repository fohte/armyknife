import { type RefObject, useEffect, useRef, useState } from 'react'

import { LaterMenu } from '#components/later-menu'
import {
  describeSavedWait,
  type SavedWait,
} from '#components/wait-condition-text'
import { WaitPalette, type WaitPaletteError } from '#components/wait-palette'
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
  mainFocusRef: RefObject<HTMLElement | null>
  onBackNow: (sessionId: string) => void
  onCancel: () => void
  onCloseWaitPalette: () => void
  onOpenWaitPalette: (sessionId: string) => void
  onSelectLater: (sessionId: string, preset: LaterPreset) => void
  onSubmitWaitForTargets: (targets: readonly string[], saved: SavedWait) => void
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
  mainFocusRef,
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
  const waitPaletteErrors: WaitPaletteError[] = [
    ...(waitPalette.error === null
      ? []
      : [{ type: 'load' as const, message: waitPalette.error }]),
    ...(waitPaletteSubmissionError === null
      ? []
      : [{ type: 'submission' as const, message: waitPaletteSubmissionError }]),
  ]

  useEffect(() => {
    if (waitPaletteOpen) {
      if (!waitPaletteWasOpen.current) setActiveCandidateId(null)
      waitPaletteWasOpen.current = true
      return
    }
    if (!waitPaletteWasOpen.current) return
    waitPaletteWasOpen.current = false
    const focusTarget = waitPaletteTriggerRef.current ?? mainFocusRef.current
    focusTarget?.focus()
  }, [mainFocusRef, waitPaletteOpen])

  if (laterSession === undefined) return null

  return waitPaletteOpen ? (
    <WaitPalette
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
      onToggleCandidate={waitPalette.toggleCandidate}
      onConditionChange={waitPalette.setCandidateCondition}
      onWait={() => {
        onSubmitWaitForTargets(
          waitPalette.selectedCandidates.flatMap(({ reference, condition }) => {
            if (reference === undefined) return []
            // The API reads a bare pull request URL as waiting for a merge.
            return [
              condition === 'approved' ? `approved:${reference}` : reference,
            ]
          }),
          describeSavedWait(
            waitPalette.selectedCandidates,
            waitPalette.sessionTask,
            waitPalette.linkedSessionCount,
          ),
        )
      }}
      query={waitPalette.query}
      recentCandidates={waitPalette.recentCandidates}
      relatedCandidates={waitPalette.relatedCandidates}
      selectedCandidates={waitPalette.selectedCandidates}
      linkedSessionCount={waitPalette.linkedSessionCount}
      sessionCategory={waitPalette.sessionCategory}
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
