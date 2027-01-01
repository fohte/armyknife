import { useCallback, useEffect, useRef, useState } from 'react'

import {
  clearSessionAttachments,
  useAttachments,
} from '#components/use-attachments'
import { useDraft } from '#components/use-composer-draft'
import {
  getSessionDirectories,
  getSessionSkillSuggestions,
  type LaunchSessionRequest,
  type SessionDirectory,
  type SessionEngine,
} from '#new-session-api'
import {
  decodeNewSessionDraft,
  emptyNewSessionDraftFields,
  encodeNewSessionDraft,
  isDefaultNewSessionDraft,
  NEW_SESSION_DRAFT_STORAGE_KEY,
  type NewSessionDraftFields,
} from '#new-session-draft'
import type { NewSessionModelSelection } from '#new-session-selection'
import {
  DEFAULT_NEW_SESSION_START_FROM,
  type NewSessionStartFrom,
  startFromBranch,
  startFromWorktree,
} from '#new-session-start-from-model'
import type { SkillSuggestion } from '#types'
import { useNewSessionModelOptions } from '#use-new-session-model-options'
import { useNewSessionVibe } from '#use-new-session-vibe'

const NEW_SESSION_ATTACHMENT_SCOPE = 'new-session'

export function useNewSession(active: boolean) {
  const {
    attachments,
    error: attachmentError,
    hasLimitError,
    isProcessingAttachments,
    onPasteFiles,
    removeAttachment,
    sendWithAttachments,
    clearError: clearAttachmentError,
  } = useAttachments(NEW_SESSION_ATTACHMENT_SCOPE)
  const [isPreparingLaunch, setIsPreparingLaunch] = useState(false)
  const isPreparingLaunchRef = useRef(false)
  const { draft: storedDraft, updateDraft } = useDraft(
    NEW_SESSION_DRAFT_STORAGE_KEY,
  )
  const [initialDraft] = useState(() => decodeNewSessionDraft(storedDraft))
  const [directoryQuery, setDirectoryQuery] = useState(
    () => initialDraft?.directoryQuery ?? '',
  )
  const [directories, setDirectories] = useState<SessionDirectory[]>([])
  const [selectedDirectory, setSelectedDirectory] =
    useState<SessionDirectory | null>(() => initialDraft?.directory ?? null)
  const [engine, setEngine] = useState<SessionEngine>(
    () => initialDraft?.engine ?? 'claude',
  )
  const [selections, setSelections] = useState<
    Record<SessionEngine, NewSessionModelSelection>
  >(
    () =>
      initialDraft?.selections ?? {
        claude: { model: null, effort: null },
        codex: { model: null, effort: null },
      },
  )
  const [startFrom, setStartFrom] = useState<NewSessionStartFrom>(
    () => initialDraft?.startFrom ?? DEFAULT_NEW_SESSION_START_FROM,
  )
  const [initialMessage, setInitialMessage] = useState(
    () => initialDraft?.initialMessage ?? '',
  )
  const {
    requested: vibeRequested,
    reset: resetVibe,
    vibe,
  } = useNewSessionVibe(active, selectedDirectory, initialDraft?.vibe ?? false)
  const [skillSuggestions, setSkillSuggestions] = useState<SkillSuggestion[]>(
    [],
  )
  const [isLoadingDirectories, setIsLoadingDirectories] = useState(false)
  const [directoryError, setDirectoryError] = useState<string | null>(null)
  const [launchError, setLaunchError] = useState<string | null>(null)
  const [restoredAt, setRestoredAt] = useState<string | null>(null)
  const activeRef = useRef(false)
  const lastFieldsRef = useRef(
    JSON.stringify(
      initialDraft === null
        ? emptyNewSessionDraftFields()
        : {
            directory: initialDraft.directory,
            directoryQuery: initialDraft.directoryQuery,
            engine: initialDraft.engine,
            selections: initialDraft.selections,
            startFrom: initialDraft.startFrom,
            vibe: initialDraft.vibe,
            initialMessage: initialDraft.initialMessage,
          },
    ),
  )
  const requestSequence = useRef(0)
  const skillSuggestionsSequence = useRef(0)
  const selectionsRef = useRef(selections)
  selectionsRef.current = selections
  // A search over an already chosen directory is not part of the draft.
  const draftQuery = selectedDirectory === null ? directoryQuery : ''
  const currentFields: NewSessionDraftFields = {
    directory: selectedDirectory,
    directoryQuery: draftQuery,
    engine,
    selections,
    startFrom,
    vibe: vibeRequested,
    initialMessage,
  }
  const draftFieldsRef = useRef(currentFields)
  draftFieldsRef.current = currentFields

  useEffect(() => {
    if (active && !activeRef.current) {
      setRestoredAt(decodeNewSessionDraft(storedDraft)?.savedAt ?? null)
    }
    activeRef.current = active
  }, [active, storedDraft])

  useEffect(() => {
    const fields: NewSessionDraftFields = {
      directory: selectedDirectory,
      directoryQuery: draftQuery,
      engine,
      selections,
      startFrom,
      vibe: vibeRequested,
      initialMessage,
    }
    const serializedFields = JSON.stringify(fields)
    if (serializedFields === lastFieldsRef.current) return
    lastFieldsRef.current = serializedFields
    if (isDefaultNewSessionDraft(fields)) {
      updateDraft('')
      return
    }
    const savedAt = new Date().toISOString()
    updateDraft(encodeNewSessionDraft(fields, savedAt))
  }, [
    draftQuery,
    engine,
    initialMessage,
    selectedDirectory,
    selections,
    updateDraft,
    startFrom,
    vibeRequested,
  ])

  const updateSelection = useCallback(
    (
      selectionEngine: SessionEngine,
      selection: NewSessionModelSelection,
      persistDraft = true,
    ) => {
      const nextSelections = {
        ...selectionsRef.current,
        [selectionEngine]: selection,
      }
      if (!persistDraft) {
        lastFieldsRef.current = JSON.stringify({
          ...draftFieldsRef.current,
          selections: nextSelections,
        })
      }
      selectionsRef.current = nextSelections
      setSelections(nextSelections)
    },
    [],
  )

  const {
    engineOptions,
    chooseModelFor,
    chooseEffortFor,
    retryFailedModelOptionsFor,
    resetModelOptions,
  } = useNewSessionModelOptions(active, selections, updateSelection)

  useEffect(() => {
    if (active) setLaunchError(null)
  }, [active])

  useEffect(() => {
    if (!active) return
    setDirectoryError(null)
    const sequence = requestSequence.current + 1
    requestSequence.current = sequence
    setIsLoadingDirectories(true)
    const timeout = window.setTimeout(() => {
      void getSessionDirectories(directoryQuery).match(
        (nextDirectories) => {
          if (requestSequence.current !== sequence) return
          setDirectories(nextDirectories)
          setIsLoadingDirectories(false)
        },
        (requestError) => {
          if (requestSequence.current !== sequence) return
          setDirectories([])
          setDirectoryError(requestError.message)
          setIsLoadingDirectories(false)
        },
      )
    }, 150)
    return () => {
      window.clearTimeout(timeout)
      requestSequence.current += 1
    }
  }, [active, directoryQuery])

  useEffect(() => {
    if (!active) {
      skillSuggestionsSequence.current += 1
      setSkillSuggestions([])
      return
    }
    const sequence = skillSuggestionsSequence.current + 1
    skillSuggestionsSequence.current = sequence
    setSkillSuggestions([])
    void getSessionSkillSuggestions(
      engine,
      selectedDirectory?.path ?? null,
    ).match(
      (skills) => {
        if (skillSuggestionsSequence.current === sequence) {
          setSkillSuggestions(skills)
        }
      },
      () => {
        if (skillSuggestionsSequence.current === sequence) {
          setSkillSuggestions([])
        }
      },
    )
    return () => {
      skillSuggestionsSequence.current += 1
    }
  }, [active, engine, selectedDirectory?.path])

  const clearDraft = useCallback(() => {
    clearSessionAttachments(NEW_SESSION_ATTACHMENT_SCOPE)
    clearAttachmentError()
    const emptyFields = emptyNewSessionDraftFields()
    lastFieldsRef.current = JSON.stringify(emptyFields)
    updateDraft('')
    setDirectoryQuery('')
    setSelectedDirectory(null)
    setEngine('claude')
    const emptySelections = {
      claude: { model: null, effort: null },
      codex: { model: null, effort: null },
    }
    selectionsRef.current = emptySelections
    setSelections(emptySelections)
    setStartFrom(DEFAULT_NEW_SESSION_START_FROM)
    resetVibe()
    setInitialMessage('')
    setLaunchError(null)
    setRestoredAt(null)
  }, [clearAttachmentError, resetVibe, updateDraft])

  const reset = useCallback(() => {
    requestSequence.current += 1
    skillSuggestionsSequence.current += 1
    clearDraft()
    setDirectories([])
    setDirectoryError(null)
    resetModelOptions()
    setSkillSuggestions([])
    setIsLoadingDirectories(false)
  }, [clearDraft, resetModelOptions])

  const changeEngine = useCallback(
    (nextEngine: SessionEngine) => {
      if (nextEngine === engine) return
      setEngine(nextEngine)
      retryFailedModelOptionsFor(nextEngine)
    },
    [engine, retryFailedModelOptionsFor],
  )

  const chooseDirectory = useCallback(
    (directory: SessionDirectory) => {
      if (
        selectedDirectory?.path !== directory.path &&
        (startFrom.kind === 'branch' || startFrom.kind === 'pull-request')
      ) {
        setStartFrom(DEFAULT_NEW_SESSION_START_FROM)
      }
      setSelectedDirectory(directory)
      setDirectoryQuery('')
      setLaunchError(null)
    },
    [selectedDirectory?.path, startFrom],
  )

  const start = useCallback(
    async (onStart: (request: LaunchSessionRequest) => void) => {
      if (selectedDirectory === null) return
      if (
        isProcessingAttachments ||
        hasLimitError ||
        isPreparingLaunchRef.current
      ) {
        return
      }
      const { error: modelOptionsError, modelOptions } = engineOptions[engine]
      // A failed model list hides the saved choice, so use the default model.
      const launchSelection =
        modelOptionsError === null
          ? selectionsRef.current[engine]
          : { model: null, effort: null }
      const launchModel = launchSelection.model
      const chosenModel = modelOptions?.models.find(
        (option) => option.id === launchModel,
      )
      const launchEffort =
        launchSelection.effort ??
        (launchModel === null ? null : (chosenModel?.defaultEffort ?? null))
      const branch = startFromBranch(startFrom)
      setLaunchError(null)
      const request: LaunchSessionRequest = {
        directory: selectedDirectory.path,
        engine,
        worktree: startFromWorktree(startFrom),
        ...(branch === undefined ? {} : { branch }),
        // Only what the button shows as on starts in vibe mode.
        ...(vibe.on ? { vibe: true } : {}),
        ...(launchModel === null ? {} : { model: launchModel }),
        ...(launchEffort === null ? {} : { reasoningEffort: launchEffort }),
        initialMessage,
      }
      if (attachments.length === 0) {
        onStart(request)
        return
      }
      isPreparingLaunchRef.current = true
      setIsPreparingLaunch(true)
      try {
        await sendWithAttachments((encodedAttachments) => {
          onStart({ ...request, attachments: [...encodedAttachments] })
          return Promise.resolve(true)
        })
      } finally {
        isPreparingLaunchRef.current = false
        setIsPreparingLaunch(false)
      }
    },
    [
      attachments,
      engine,
      engineOptions,
      hasLimitError,
      initialMessage,
      isProcessingAttachments,
      selectedDirectory,
      sendWithAttachments,
      startFrom,
      vibe.on,
    ],
  )

  return {
    directoryQuery,
    directories,
    selectedDirectory,
    engine,
    engineOptions,
    startFrom,
    vibe,
    initialMessage,
    attachments,
    attachmentError,
    isProcessingAttachments,
    isPreparingLaunch,
    restoredAt,
    skillSuggestions,
    isLoadingDirectories,
    directoryError,
    launchError,
    setLaunchError,
    setDirectoryQuery,
    chooseDirectory,
    setEngine: changeEngine,
    chooseModelFor,
    chooseEffortFor,
    retryModelOptions: retryFailedModelOptionsFor,
    setStartFrom,
    setInitialMessage,
    addAttachments: onPasteFiles,
    removeAttachment,
    start,
    clearDraft,
    reset,
  }
}

export type NewSessionState = ReturnType<typeof useNewSession>
