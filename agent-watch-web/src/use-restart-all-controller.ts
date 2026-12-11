import { useCallback, useRef, useState } from 'react'

import type {
  AsyncActionOutcome,
  StartAsyncActionOptions,
} from '#async-action-feedback'
import {
  cancelAllRestartsActionOutcome,
  cancelAllRestartsRequestError,
  restartAllActionOutcome,
  restartAllRequestError,
} from '#restart-all-action'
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

export function useRestartAllController(
  apiOverride?: RestartAllApi,
  startAsyncAction: (options: StartAsyncActionOptions) => number,
) {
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

  const cancelAllPendingRestarts = useCallback(() => {
    if (operationInFlight.current) return
    operationInFlight.current = true
    setDialogState(null)
    const run = async (): Promise<AsyncActionOutcome> => {
      const response = await restartAllApi.cancelAll()
      const outcome = response.match(cancelAllRestartsActionOutcome, (error) =>
        cancelAllRestartsRequestError(
          error.message || 'Could not cancel scheduled restarts.',
        ),
      )
      operationInFlight.current = false
      return outcome
    }
    const options: StartAsyncActionOptions = {
      kind: 'cancel_all_restarts',
      sessionId: 'all-sessions',
      sessionTitle: 'All sessions',
      run,
    }
    startAsyncAction(options)
  }, [restartAllApi, startAsyncAction])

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

  const confirmRestartAll = useCallback(() => {
    if (
      dialogState?.kind !== 'confirm' ||
      dialogState.previewLoading === true ||
      operationInFlight.current
    ) {
      return
    }
    const { mode, preview } = dialogState
    if (preview.targets.length === 0) return
    operationInFlight.current = true
    setDialogState(null)
    const run = async (): Promise<AsyncActionOutcome> => {
      const response = await restartAllApi.restartSessions(
        mode,
        preview.targets.map(({ sessionId }) => sessionId),
      )
      const outcome = response.match(
        (value) => restartAllActionOutcome(preview, value),
        (error) =>
          restartAllRequestError(
            error.message || 'Could not restart the sessions.',
          ),
      )
      operationInFlight.current = false
      return outcome
    }
    const options: StartAsyncActionOptions = {
      kind: 'restart_all',
      sessionId: 'all-sessions',
      sessionTitle: 'All sessions',
      run,
    }
    startAsyncAction(options)
  }, [dialogState, restartAllApi, startAsyncAction])

  return {
    dialogState,
    startRestartAll,
    cancelAllPendingRestarts,
    cancelDialog,
    changeEngine,
    confirmRestartAll,
  }
}
