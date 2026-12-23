import type { RestartAllDialogState } from '#restart-all-types'

type ConfirmState = Extract<RestartAllDialogState, { kind: 'confirm' }>

export function restartAllSelection({
  engine,
  preview,
  updateToLatestModel,
}: ConfirmState) {
  // The choice does not apply to Codex, but is kept for the other engines.
  const update = updateToLatestModel === true && engine !== 'codex'
  const stoppedSessionIds = update
    ? preview.stopped.map(({ sessionId }) => sessionId)
    : undefined
  const noTargets = preview.targets.length === 0
  const onlyStopped = noTargets && (stoppedSessionIds?.length ?? 0) > 0
  return {
    update,
    stoppedSessionIds,
    onlyStopped,
    blocked: noTargets && !onlyStopped,
  }
}
