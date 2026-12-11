import { useCallback, useRef, useState } from 'react'

import {
  cancelAllRestarts,
  getRestartAllPreview,
  restartAllSessions,
} from '#restart-all-http'
import type {
  RestartAllDialogState,
  RestartAllEngine,
  RestartAllMode,
} from '#restart-all-types'

type RestartAllApi = {
  getPreview: typeof getRestartAllPreview
  restartSessions: typeof restartAllSessions
  cancelAll: typeof cancelAllRestarts
}

const defaultRestartAllApi = {
  getPreview: getRestartAllPreview,
  restartSessions: restartAllSessions,
  cancelAll: cancelAllRestarts,
}

type PreviewLoadingState = Extract<
  RestartAllDialogState,
  { kind: 'loading-preview' | 'confirm' }
>

export function useRestartAllController(apiOverride?: RestartAllApi) {
  const restartAllApi = apiOverride ?? defaultRestartAllApi
  const [dialogState, setDialogState] = useState<RestartAllDialogState | null>(
    null,
  )
  const operationGeneration = useRef(0)
  const operationInFlight = useRef(false)

  const loadPreview = useCallback(
    async (
      mode: RestartAllMode,
      engine: RestartAllEngine,
      loadingState: PreviewLoadingState,
      replacePendingPreview = false,
    ) => {
      if (operationInFlight.current && !replacePendingPreview) return
      operationInFlight.current = true
      const generation = ++operationGeneration.current
      setDialogState(loadingState)
      const preview = await restartAllApi.getPreview(
        engine === 'all' ? undefined : engine,
      )
      if (generation !== operationGeneration.current) return
      operationInFlight.current = false
      preview.match(
        (value) => {
          setDialogState({ kind: 'confirm', mode, engine, preview: value })
        },
        (error) => {
          setDialogState({
            kind: 'error',
            message: error.message || 'Could not check restart targets.',
          })
        },
      )
    },
    [restartAllApi],
  )

  const startRestartAll = useCallback(
    async (mode: RestartAllMode) => {
      await loadPreview(mode, 'all', { kind: 'loading-preview', mode })
    },
    [loadPreview],
  )

  const cancelAllPendingRestarts = useCallback(async () => {
    if (operationInFlight.current) return
    operationInFlight.current = true
    const generation = ++operationGeneration.current
    setDialogState({ kind: 'canceling' })
    const response = await restartAllApi.cancelAll()
    if (generation !== operationGeneration.current) return
    operationInFlight.current = false
    response.match(
      (value) => {
        setDialogState({ kind: 'cancel-result', response: value })
      },
      (error) => {
        setDialogState({
          kind: 'error',
          message: error.message || 'Could not cancel scheduled restarts.',
        })
      },
    )
  }, [restartAllApi])

  const cancelDialog = useCallback(() => {
    operationGeneration.current += 1
    operationInFlight.current = false
    setDialogState(null)
  }, [])

  const changeEngine = useCallback(
    async (engine: RestartAllEngine) => {
      if (dialogState?.kind !== 'confirm' || dialogState.engine === engine) {
        return
      }
      const replacePendingPreview = dialogState.previewLoading === true
      if (operationInFlight.current && !replacePendingPreview) return
      await loadPreview(
        dialogState.mode,
        engine,
        {
          kind: 'confirm',
          mode: dialogState.mode,
          engine,
          preview: { targets: [], excluded: [], unknown: [] },
          previewLoading: true,
        },
        replacePendingPreview,
      )
    },
    [dialogState, loadPreview],
  )

  const confirmRestartAll = useCallback(async () => {
    if (
      dialogState?.kind !== 'confirm' ||
      dialogState.previewLoading === true ||
      operationInFlight.current
    ) {
      return
    }
    const { mode, engine, preview } = dialogState
    if (preview.targets.length === 0) return
    operationInFlight.current = true
    const generation = ++operationGeneration.current
    setDialogState({ kind: 'submitting', mode, engine, preview })
    const response = await restartAllApi.restartSessions(
      mode,
      preview.targets.map(({ sessionId }) => sessionId),
    )
    if (generation !== operationGeneration.current) return
    operationInFlight.current = false
    response.match(
      (value) => {
        setDialogState({
          kind: 'restart-result',
          mode,
          preview,
          response: value,
        })
      },
      (error) => {
        setDialogState({
          kind: 'error',
          message: error.message || 'Could not restart the sessions.',
        })
      },
    )
  }, [dialogState, restartAllApi])

  return {
    dialogState,
    startRestartAll,
    cancelAllPendingRestarts,
    cancelDialog,
    changeEngine,
    confirmRestartAll,
  }
}
