import '#components/new-session-panel.css'
import '#components/new-session.css'

import { useLayoutEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'

import {
  handleAttachmentFileInputChange,
  handleAttachmentPaste,
} from '#components/attachment-preview-list'
import { handleComposeEnter, isImeKey } from '#components/compose-keys'
import { Composer } from '#components/composer'
import { DirectoryField } from '#components/directory-field'
import { DirectorySearch } from '#components/directory-search'
import { formatDirectoryName } from '#components/format-directory-name'
import {
  type NewSessionKeyHintMode,
  newSessionKeyHintModeOf,
  NewSessionKeyHints,
} from '#components/new-session-key-hints'
import { NewSessionRestoredNotice } from '#components/new-session-restored-notice'
import {
  type NewSessionSetting,
  NewSessionSettings,
} from '#components/new-session-settings'
import { NewSessionStartFrom } from '#components/new-session-start-from'
import { NewSessionVibeToggle } from '#components/new-session-vibe-toggle'
import {
  skillCompletionTextareaAttributes,
  SkillSuggestionList,
  useSkillCompletion,
} from '#components/skill-completion'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import {
  resizeMessageField,
  useNewSessionMessageLayout,
} from '#components/use-new-session-message-layout'
import type { LaunchSessionRequest, SessionDirectory } from '#new-session-api'
import type { Session } from '#types'
import type { NewSessionState } from '#use-new-session'
import { useNewSessionStartFrom } from '#use-new-session-start-from'

type NewSessionPanelBaseProps = {
  state: NewSessionState
  isMobile?: boolean
  launchPending?: boolean
  autoFocus?: boolean
  now?: Date
  defaultChangingDirectory?: boolean
  defaultOpenSetting?: NewSessionSetting
  defaultFocusedSetting?: NewSessionSetting
  sessions?: readonly Session[]
  onOpenSession?: (id: string) => void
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
    defaultChangingDirectory = false,
    defaultOpenSetting,
    defaultFocusedSetting,
    sessions = [],
    onOpenSession = () => undefined,
    onClose,
    onStart,
  } = props
  const sectionRef = useRef<HTMLElement>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const [isChangingDirectory, setIsChangingDirectory] = useState(
    defaultChangingDirectory,
  )
  const [openSetting, setOpenSetting] = useState<NewSessionSetting | null>(
    defaultOpenSetting ?? null,
  )
  const [focusedMode, setFocusedMode] =
    useState<NewSessionKeyHintMode>('message')
  const choosingDirectory = state.selectedDirectory === null
  const startFrom = useNewSessionStartFrom(
    state.selectedDirectory?.path ?? null,
    state.startFrom,
    state.setStartFrom,
  )
  const inputValue = state.initialMessage
  const locked = launchPending || state.isPreparingLaunch
  const statusText =
    state.attachmentError ??
    state.launchError ??
    (state.isPreparingLaunch || state.isProcessingAttachments
      ? 'Preparing attachments…'
      : launchPending
        ? 'Waiting for session feed…'
        : undefined)

  const start = () => {
    if (launchPending || choosingDirectory || state.isPreparingLaunch) return
    void state.start(onStart)
  }

  const skillCompletion = useSkillCompletion({
    draft: inputValue,
    engine: choosingDirectory ? undefined : state.engine,
    skills: state.skillSuggestions,
    onDraftChange: state.setInitialMessage,
    onKeyDown: (event) => {
      if (isImeKey(event) || event.key !== 'Enter') return
      handleComposeEnter(event, {
        isMobile,
        updateDraft: state.setInitialMessage,
        submit: start,
      })
    },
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
    : {}

  useNewSessionMessageLayout(
    inputRef,
    skillCompletion.suggestionsRef,
    inputValue,
    choosingDirectory,
  )

  // Disabled controls drop the focus, and Escape has to keep closing.
  useLayoutEffect(() => {
    if (!locked) return
    const section = sectionRef.current
    const focused = document.activeElement
    if (focused === document.body || section?.contains(focused) === true) {
      section?.focus()
    }
  }, [locked])

  useLayoutEffect(() => {
    if (state.launchError !== null && !locked) inputRef.current?.focus()
  }, [inputRef, locked, state.launchError])

  // A failed image preparation is reported as an attachment error, which also
  // comes up while editing, so only the end of a launch moves the focus.
  const wasLockedRef = useRef(locked)
  useLayoutEffect(() => {
    const unlocked = wasLockedRef.current && !locked
    wasLockedRef.current = locked
    if (unlocked && state.attachmentError !== null) inputRef.current?.focus()
  }, [inputRef, locked, state.attachmentError])

  const chooseDirectory = (directory: SessionDirectory) => {
    state.chooseDirectory(directory)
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

  return (
    <section
      aria-label={place === 'palette' ? 'New session' : undefined}
      className={`new-session-panel${isMobile ? ' is-mobile' : ''}${place === 'palette' ? ' is-palette' : ' is-pane'}`}
      onFocus={(event) => {
        const mode = newSessionKeyHintModeOf(event.target)
        if (mode !== null) setFocusedMode(mode)
      }}
      onKeyDown={(event) => {
        // An open list or popover has already taken its own Escape.
        if (event.key !== 'Escape' || event.defaultPrevented) return
        if (isImeKey(event)) {
          // The document-level listener that dismisses suggestions must not see it.
          event.stopPropagation()
          return
        }
        event.preventDefault()
        // The popover's own Escape runs after this handler unless focus is in it.
        if (state.vibe.note === null) onClose()
        else state.vibe.dismissNote()
      }}
      onMouseDown={(event) => {
        event.stopPropagation()
      }}
      ref={sectionRef}
      tabIndex={-1}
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
          <form
            aria-label="New session"
            className="new-session-panel-form"
            onSubmit={(event) => {
              // Only the send button and the message field start a session.
              event.preventDefault()
            }}
          >
            <DirectoryField
              directory={state.selectedDirectory}
              disabled={locked || state.isProcessingAttachments}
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
            <NewSessionStartFrom
              activeKey={startFrom.activeKey}
              branches={startFrom.branches}
              branchesStatus={startFrom.branchesStatus}
              disabled={locked}
              isMobile={isMobile}
              isOpen={startFrom.isOpen}
              onActiveKeyChange={startFrom.setActiveKey}
              onClose={startFrom.close}
              onOpen={startFrom.open}
              onOpenSession={onOpenSession}
              onQueryChange={startFrom.setQuery}
              onRetryPullRequests={startFrom.retryPullRequests}
              onSelect={(selection) => {
                startFrom.select(selection)
                inputRef.current?.focus()
              }}
              pullRequests={startFrom.pullRequests}
              pullRequestsStatus={startFrom.pullRequestsStatus}
              query={startFrom.query}
              sessions={sessions}
              value={state.startFrom}
              {...(now === undefined ? {} : { now })}
            />
            <div className="new-session-message">
              <span className="new-session-message-label">First message</span>
              <Composer
                isMobile={isMobile}
                isBusy={locked || state.isProcessingAttachments}
                attachments={state.attachments}
                {...(locked
                  ? {}
                  : { onRemoveAttachment: state.removeAttachment })}
                onAddAttachments={() => fileInputRef.current?.click()}
                addDisabled={locked}
                addLabel="Attach files"
                footerControls={
                  <NewSessionSettings
                    disabled={locked}
                    focusedSetting={defaultFocusedSetting}
                    isMobile={isMobile}
                    onOpenSettingChange={setOpenSetting}
                    openSetting={openSetting}
                    state={state}
                  />
                }
                trailingAction={
                  <NewSessionVibeToggle
                    access={state.vibe.access}
                    directoryName={formatDirectoryName(
                      state.selectedDirectory.path,
                    )}
                    disabled={locked}
                    isMobile={isMobile}
                    note={state.vibe.note}
                    on={state.vibe.on}
                    onDismissNote={state.vibe.dismissNote}
                    onPress={state.vibe.press}
                    onRetry={state.vibe.retry}
                    place={place}
                  />
                }
                onSend={start}
                sendLabel="Start session"
                sendState={
                  locked || state.isProcessingAttachments ? 'dim' : 'on'
                }
                statusRole={
                  state.attachmentError !== null || state.launchError !== null
                    ? 'alert'
                    : 'status'
                }
                {...(statusText === undefined ? {} : { statusText })}
              >
                <textarea
                  ref={inputRef}
                  aria-label="First message"
                  {...textareaAttributes}
                  autoComplete="off"
                  // The open directory search or a setting takes the focus
                  // instead.
                  autoFocus={
                    autoFocus &&
                    !isChangingDirectory &&
                    defaultFocusedSetting === undefined
                  }
                  className="new-session-panel-input"
                  disabled={locked}
                  onChange={(event) => {
                    resizeMessageField(event.currentTarget)
                    state.vibe.dismissNote()
                    skillCompletion.handleChange(event)
                  }}
                  onSelect={skillCompletion.handleSelect}
                  onPaste={(event) => {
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
              </Composer>
              {state.restoredAt === null ? null : (
                <NewSessionRestoredNotice
                  disabled={locked}
                  savedAt={state.restoredAt}
                  {...(now === undefined ? {} : { now })}
                  isMobile={isMobile}
                  onClear={() => {
                    flushSync(state.clearDraft)
                    sectionRef.current
                      ?.querySelector<HTMLInputElement>(
                        'input[role="combobox"]',
                      )
                      ?.focus()
                  }}
                />
              )}
            </div>
            <input
              ref={fileInputRef}
              type="file"
              hidden
              multiple
              disabled={locked}
              onChange={(event) => {
                handleAttachmentFileInputChange(
                  event,
                  state.addAttachments,
                  inputRef.current,
                )
              }}
            />
          </form>
        </div>
      )}
      {isMobile ? null : (
        <NewSessionKeyHints
          mode={
            locked
              ? 'locked'
              : choosingDirectory ||
                  isChangingDirectory ||
                  skillCompletion.isOpen ||
                  startFrom.isOpen
                ? 'choose'
                : state.vibe.note === 'failed'
                  ? 'retry'
                  : openSetting === null
                    ? focusedMode
                    : openSetting === 'model' &&
                        state.engineOptions[state.engine].error !== null
                      ? 'retry'
                      : 'choose'
          }
        />
      )}
    </section>
  )
}
