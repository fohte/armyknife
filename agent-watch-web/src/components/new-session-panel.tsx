import '#components/new-session-panel.css'
import '#components/new-session.css'

import { useEffect, useId, useRef, useState } from 'react'
import { flushSync } from 'react-dom'

import {
  handleAttachmentFileInputChange,
  handleAttachmentPaste,
} from '#components/attachment-preview-list'
import { isImeKey } from '#components/compose-keys'
import { Composer } from '#components/composer'
import { DirectoryField } from '#components/directory-field'
import { DirectorySearch } from '#components/directory-search'
import { NewSessionOptionList } from '#components/new-session-option-list'
import { NewSessionRestoredNotice } from '#components/new-session-restored-notice'
import {
  skillCompletionTextareaAttributes,
  SkillSuggestionList,
  useSkillCompletion,
} from '#components/skill-completion'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import { useNewSessionPanelKeys } from '#components/use-new-session-panel-keys'
import type { LaunchSessionRequest, SessionDirectory } from '#new-session-api'
import type { NewSessionRow } from '#new-session-rows'
import type { NewSessionState } from '#use-new-session'

type NewSessionPanelBaseProps = {
  state: NewSessionState
  isMobile?: boolean
  launchPending?: boolean
  autoFocus?: boolean
  now?: Date
  defaultRow?: NewSessionRow
  defaultChangingDirectory?: boolean
  onClose: () => void
  onStart: (request: LaunchSessionRequest) => void
}

type NewSessionPanelProps = NewSessionPanelBaseProps &
  (
    | { place: 'palette'; onOpenForm: () => void }
    | { place: 'pane'; onOpenForm?: undefined }
  )

export function NewSessionPanel(props: NewSessionPanelProps) {
  const {
    state,
    place,
    isMobile = false,
    launchPending = false,
    autoFocus = place === 'palette' && !isMobile,
    now,
    defaultRow = 'engine',
    defaultChangingDirectory = false,
    onClose,
    onStart,
  } = props
  const panelId = useId()
  const sectionRef = useRef<HTMLElement>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const [activeRow, setActiveRow] = useState<NewSessionRow>(defaultRow)
  const [isChangingDirectory, setIsChangingDirectory] = useState(
    defaultChangingDirectory,
  )
  const choosingDirectory = state.selectedDirectory === null
  const inputValue = state.initialMessage
  const statusText =
    state.attachmentError ??
    state.launchError ??
    (state.isPreparingLaunch || state.isProcessingAttachments
      ? 'Preparing attachments…'
      : launchPending
        ? 'Waiting for session feed…'
        : undefined)
  const listId = `${panelId}-list`
  const handleKeyDown = useNewSessionPanelKeys({
    state,
    activeRow,
    setActiveRow,
    launchPending,
    isMobile,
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
        'aria-activedescendant': `${listId}-${state.engine}-${activeRow}`,
      }

  useEffect(() => {
    const input = inputRef.current
    if (input === null) return
    input.style.height = 'auto'
    input.style.height = `${String(input.scrollHeight)}px`
  }, [inputValue, choosingDirectory])

  const chooseDirectory = (directory: SessionDirectory) => {
    state.chooseDirectory(directory)
    setActiveRow('engine')
    setIsChangingDirectory(false)
  }

  const selectFirstDirectory = (directory: SessionDirectory) => {
    // Rendered at once, as iOS shows the keyboard only for focus moved while
    // the tap is handled.
    flushSync(() => {
      chooseDirectory(directory)
    })
    if (props.place === 'palette' && isMobile) props.onOpenForm()
    else inputRef.current?.focus()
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
      ref={sectionRef}
    >
      {isMobile && place === 'palette' ? (
        <header className="new-session-panel-mobile-header">
          <span aria-hidden="true">⌕</span>
          <span>Jump to</span>
          <button onClick={onClose} type="button">
            Cancel
          </button>
        </header>
      ) : place === 'palette' && !choosingDirectory ? (
        <header className="new-session-header">
          <h1>New session</h1>
        </header>
      ) : null}
      {state.selectedDirectory === null ? (
        <div className="new-session-panel-search">
          <DirectorySearch
            autoFocus={autoFocus}
            isMobile={isMobile}
            {...(now === undefined ? {} : { now })}
            onSelect={selectFirstDirectory}
            state={state}
          />
          {state.attachments.length === 0 &&
          state.attachmentError === null ? null : (
            <div className="new-session-panel-search-attachments">
              {state.attachments.map(({ id, name, previewUrl }) =>
                previewUrl === null ? (
                  <span key={id}>{name}</span>
                ) : (
                  <img alt={name} key={id} src={previewUrl} />
                ),
              )}
              {state.attachmentError === null ? (
                <span role="status">Added to the first message</span>
              ) : (
                <span role="alert">{state.attachmentError}</span>
              )}
            </div>
          )}
        </div>
      ) : (
        <div className="new-session-panel-body">
          <DirectoryField
            directory={state.selectedDirectory}
            disabled={
              launchPending ||
              state.isProcessingAttachments ||
              state.isPreparingLaunch
            }
            isMobile={isMobile}
            {...(now === undefined ? {} : { now })}
            onOpenChange={setIsChangingDirectory}
            onSelect={(directory) => {
              // iOS shows the keyboard only for focus moved while the tap is
              // handled.
              inputRef.current?.focus()
              chooseDirectory(directory)
            }}
            open={isChangingDirectory}
            state={state}
          />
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
                launchPending ||
                state.isProcessingAttachments ||
                state.isPreparingLaunch
                  ? 'dim'
                  : 'on'
              }
              statusRole={
                state.attachmentError !== null || state.launchError !== null
                  ? 'alert'
                  : 'status'
              }
              {...(statusText === undefined ? {} : { statusText })}
            >
              <div className="new-session-panel-input-row">
                <textarea
                  ref={inputRef}
                  aria-label="First message"
                  {...textareaAttributes}
                  autoComplete="off"
                  // The open directory search takes the focus instead.
                  autoFocus={autoFocus && !isChangingDirectory}
                  className="new-session-panel-input"
                  onChange={(event) => {
                    event.currentTarget.style.height = 'auto'
                    event.currentTarget.style.height = `${String(event.currentTarget.scrollHeight)}px`
                    skillCompletion.handleChange(event)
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
                  placeholder="First message (optional)"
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
                flushSync(state.clearDraft)
                sectionRef.current
                  ?.querySelector<HTMLInputElement>('input[role="combobox"]')
                  ?.focus()
              }}
            />
          )}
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
        </div>
      )}
      {isMobile ? null : (
        <div
          aria-label="Keyboard shortcuts"
          className="new-session-panel-key-hints"
        >
          {choosingDirectory || isChangingDirectory ? (
            <>
              <span>↑↓ Move</span>
              <span>↵ Choose</span>
              <span>Esc Close</span>
            </>
          ) : activeRow === 'engine' ? (
            <>
              <span>↵ Start</span>
              <span>↑↓ Engine and options</span>
              <span>⇧↵ / ⌥↵ New line</span>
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
