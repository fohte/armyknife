import '#components/new-session-panel.css'
import '#components/new-session.css'

import { Folder } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'

import {
  handleAttachmentFileInputChange,
  handleAttachmentPaste,
} from '#components/attachment-preview-list'
import { isImeKey } from '#components/compose-keys'
import { Composer } from '#components/composer'
import { NewSessionOptionList } from '#components/new-session-option-list'
import { NewSessionRestoredNotice } from '#components/new-session-restored-notice'
import { SessionDirectoryList } from '#components/session-directory-list'
import {
  skillCompletionTextareaAttributes,
  SkillSuggestionList,
  useSkillCompletion,
} from '#components/skill-completion'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import { useNewSessionPanelKeys } from '#components/use-new-session-panel-keys'
import type { LaunchSessionRequest } from '#new-session-api'
import type { NewSessionRow } from '#new-session-rows'
import type { NewSessionState } from '#use-new-session'

type NewSessionPanelBaseProps = {
  state: NewSessionState
  isMobile?: boolean
  launchPending?: boolean
  autoFocus?: boolean
  now?: Date
  defaultRow?: NewSessionRow
  onClose: () => void
  onStart: (request: LaunchSessionRequest) => void
}

type NewSessionPanelProps = NewSessionPanelBaseProps &
  (
    | { place: 'palette'; onOpenForm: () => void }
    | { place: 'pane'; onOpenForm?: undefined }
  )

function directoryName(path: string) {
  return path.split('/').filter(Boolean).at(-1) ?? path
}

export function NewSessionPanel(props: NewSessionPanelProps) {
  const {
    state,
    place,
    isMobile = false,
    launchPending = false,
    autoFocus = place === 'palette' && !isMobile,
    now,
    defaultRow = 'engine',
    onClose,
    onStart,
  } = props
  const panelId = useId()
  const fileInputRef = useRef<HTMLInputElement>(null)
  const [activeRow, setActiveRow] = useState<NewSessionRow>(defaultRow)
  const [activeDirectoryIndex, setActiveDirectoryIndex] = useState(0)
  const choosingDirectory = state.selectedDirectory === null
  const inputValue = choosingDirectory
    ? state.directoryQuery
    : state.initialMessage
  const inputLabel = choosingDirectory ? 'Directory' : 'First message'
  const statusText =
    state.attachmentError ??
    (choosingDirectory
      ? 'Choose a directory to start'
      : (state.error ??
        (state.isPreparingLaunch || state.isProcessingAttachments
          ? 'Preparing attachments…'
          : launchPending
            ? 'Waiting for session feed…'
            : undefined)))
  const listId = `${panelId}-list`
  const activeDescendant = choosingDirectory
    ? state.directories[activeDirectoryIndex] === undefined
      ? undefined
      : `${panelId}-directory-option-${String(activeDirectoryIndex)}`
    : `${listId}-${state.engine}-${activeRow}`
  const onOpenForm =
    props.place === 'palette' ? props.onOpenForm : () => undefined
  const handleKeyDown = useNewSessionPanelKeys({
    state,
    place,
    activeRow,
    setActiveRow,
    activeDirectoryIndex,
    setActiveDirectoryIndex,
    launchPending,
    isMobile,
    onOpenForm,
    onStart,
  })
  const skillCompletion = useSkillCompletion({
    draft: inputValue,
    engine: choosingDirectory ? undefined : state.engine,
    skills: state.skillSuggestions,
    onDraftChange: state.setInitialMessage,
    onKeyDown: handleKeyDown,
  })
  const inputRef = skillCompletion.textareaRef
  useDismissableLayer(skillCompletion.isOpen, skillCompletion.dismiss, [
    skillCompletion.textareaRef,
    skillCompletion.suggestionsRef,
  ])
  const textareaAttributes = skillCompletion.isOpen
    ? skillCompletionTextareaAttributes({
        isOpen: true,
        id: skillCompletion.suggestionsId,
        selectedIndex: skillCompletion.selectedSkillIndex,
      })
    : {
        'aria-controls': listId,
        ...(activeDescendant === undefined
          ? {}
          : { 'aria-activedescendant': activeDescendant }),
      }

  useEffect(() => {
    if (!choosingDirectory) setActiveDirectoryIndex(0)
  }, [choosingDirectory])

  useEffect(() => {
    const input = inputRef.current
    if (input === null) return
    input.style.height = 'auto'
    input.style.height = `${String(input.scrollHeight)}px`
  }, [inputValue])

  const selectDirectory = (directory: (typeof state.directories)[number]) => {
    state.chooseDirectory(directory)
    setActiveRow('engine')
    inputRef.current?.focus()
    if (props.place === 'palette') props.onOpenForm()
  }

  const start = () => {
    if (launchPending || choosingDirectory || state.isPreparingLaunch) return
    void state.start(onStart, state.engine)
  }

  return (
    <section
      aria-label={place === 'palette' ? 'New session' : undefined}
      className={`new-session-panel${isMobile ? ' is-mobile' : ''}${place === 'palette' ? ' is-palette' : ' is-pane'}`}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return
        if (isImeKey(event)) {
          // The document-level listener that dismisses suggestions must not see it.
          event.stopPropagation()
          return
        }
        event.preventDefault()
        onClose()
      }}
      onMouseDown={(event) => {
        event.stopPropagation()
      }}
    >
      {isMobile && place === 'palette' ? (
        <header className="new-session-panel-mobile-header">
          <span aria-hidden="true">⌕</span>
          <span>Jump to</span>
          <button onClick={onClose} type="button">
            Cancel
          </button>
        </header>
      ) : null}
      <form
        aria-label="First message"
        className="new-session-panel-form"
        onSubmit={(event) => {
          event.preventDefault()
          start()
        }}
      >
        <Composer
          isMobile={isMobile}
          isBusy={
            launchPending ||
            state.isProcessingAttachments ||
            state.isPreparingLaunch
          }
          attachments={state.attachments}
          {...(state.isPreparingLaunch
            ? {}
            : { onRemoveAttachment: state.removeAttachment })}
          onAddAttachments={() => fileInputRef.current?.click()}
          addDisabled={state.isPreparingLaunch}
          sendLabel="Start session"
          sendState={
            choosingDirectory
              ? 'off'
              : launchPending ||
                  state.isProcessingAttachments ||
                  state.isPreparingLaunch
                ? 'dim'
                : 'on'
          }
          statusRole={
            state.attachmentError !== null ||
            (!choosingDirectory && state.error !== null)
              ? 'alert'
              : 'status'
          }
          {...(statusText === undefined ? {} : { statusText })}
        >
          <div className="new-session-panel-input-row">
            {place === 'palette' ? (
              <span className="new-session-panel-command-chip">
                › New session
              </span>
            ) : null}
            {state.selectedDirectory === null ? null : (
              <button
                aria-label={`Change directory, currently ${state.selectedDirectory.path}`}
                className="new-session-panel-directory-chip"
                onClick={() => {
                  state.chooseDirectory(null)
                  setActiveRow('engine')
                  inputRef.current?.focus()
                }}
                type="button"
              >
                <Folder aria-hidden="true" size={13} />
                <span>{directoryName(state.selectedDirectory.path)}</span>
              </button>
            )}
            <textarea
              ref={inputRef}
              aria-label={inputLabel}
              {...textareaAttributes}
              autoComplete="off"
              autoFocus={autoFocus}
              className="new-session-panel-input"
              onChange={(event) => {
                event.currentTarget.style.height = 'auto'
                event.currentTarget.style.height = `${String(event.currentTarget.scrollHeight)}px`
                if (choosingDirectory) {
                  state.setDirectoryQuery(event.currentTarget.value)
                  setActiveDirectoryIndex(0)
                } else {
                  skillCompletion.handleChange(event)
                }
              }}
              onSelect={skillCompletion.handleSelect}
              onPaste={(event) => {
                if (state.isPreparingLaunch) {
                  if (event.clipboardData.files.length > 0)
                    event.preventDefault()
                  return
                }
                handleAttachmentPaste(event, state.addAttachments)
              }}
              onKeyDown={skillCompletion.handleKeyDown}
              placeholder={
                choosingDirectory
                  ? 'Search directories or enter a path'
                  : 'First message (optional)'
              }
              rows={1}
              value={inputValue}
            />
            {skillCompletion.isOpen ? (
              <SkillSuggestionList
                ref={skillCompletion.suggestionsRef}
                id={skillCompletion.suggestionsId}
                completion={skillCompletion.completion}
                skills={skillCompletion.matchingSkills}
                selectedIndex={skillCompletion.selectedSkillIndex}
                onSelect={skillCompletion.selectSkill}
              />
            ) : null}
          </div>
        </Composer>
        <input
          ref={fileInputRef}
          type="file"
          hidden
          multiple
          disabled={state.isPreparingLaunch}
          onChange={(event) => {
            handleAttachmentFileInputChange(
              event,
              state.addAttachments,
              inputRef.current,
            )
          }}
        />
      </form>
      {state.restoredAt === null ? null : (
        <NewSessionRestoredNotice
          savedAt={state.restoredAt}
          {...(now === undefined ? {} : { now })}
          isMobile={isMobile}
          onClear={() => {
            state.clearDraft()
            inputRef.current?.focus()
          }}
        />
      )}
      {choosingDirectory ? (
        <SessionDirectoryList
          activeIndex={activeDirectoryIndex}
          directories={state.directories}
          error={state.error}
          focusStaysInInput
          id={listId}
          idPrefix={`${panelId}-directory`}
          isLoading={state.isLoadingDirectories}
          isMobile={isMobile}
          {...(now === undefined ? {} : { now })}
          onActiveIndexChange={setActiveDirectoryIndex}
          onSelect={selectDirectory}
          showEnterKey={!isMobile}
        />
      ) : (
        <NewSessionOptionList
          activeRow={activeRow}
          id={listId}
          isMobile={isMobile}
          onRowChange={setActiveRow}
          onStart={(engine) => {
            if (!launchPending) void state.start(onStart, engine)
          }}
          state={state}
        />
      )}
      {isMobile ? null : (
        <div
          aria-label="Keyboard shortcuts"
          className="new-session-panel-key-hints"
        >
          {choosingDirectory ? (
            <>
              <span>↑↓ Move</span>
              <span>
                ↵ {place === 'palette' ? 'Open in New session' : 'Choose'}
              </span>
              {place === 'palette' ? <span>Tab Write here</span> : null}
              <span>Esc Close</span>
            </>
          ) : activeRow === 'engine' ? (
            <>
              <span>↵ Start</span>
              <span>↑↓ Engine and options</span>
              <span>⇧↵ / ⌥↵ New line</span>
              <span>⌫ Change directory</span>
              <span>Esc Close</span>
            </>
          ) : (
            <>
              <span>←→ Change</span>
              <span>↑↓ Move</span>
              <span>
                ↵ Start with{' '}
                {state.engine === 'claude' ? 'Claude Code' : 'Codex'}
              </span>
              <span>Esc Close</span>
            </>
          )}
        </div>
      )}
    </section>
  )
}
