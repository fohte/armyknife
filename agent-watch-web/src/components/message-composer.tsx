import '#components/message-composer.css'

import { Button } from '@fohte/ui/button'
import { CircleStop } from 'lucide-react'
import type { ClipboardEvent, KeyboardEvent, SubmitEvent } from 'react'
import { useLayoutEffect, useRef } from 'react'

import {
  type AttachmentPreview,
  handleAttachmentFileInputChange,
  handleAttachmentPaste,
} from '#components/attachment-preview-list'
import { Composer } from '#components/composer'
import { useSessionConversationKeyboardActive } from '#components/session-conversation-keyboard-context'
import {
  skillCompletionTextareaAttributes,
  SkillSuggestionList,
  useSkillCompletion,
} from '#components/skill-completion'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import { keepFieldFocused } from '#components/use-pending-cards-layout'
import type { Session, SkillSuggestion } from '#types'

type MessageComposerProps = {
  draft: string
  focusDraft?: string | null
  focusRequestId?: number | null
  onFocusRequestHandled?: (requestId: number) => void
  actionsSettled?: boolean
  placeholder: string
  // Whether there is a conversation whose messages the keys can move between.
  messageMovesAvailable?: boolean
  disabled: boolean
  isSending: boolean
  isProcessingAttachments: boolean
  isMobile: boolean
  // Turns the phone reply into one line. Screens that leave it out always show
  // the tall form.
  keyboardClosed?: boolean
  canInterrupt: boolean
  isInterrupting?: boolean
  attachments: readonly ComposerAttachment[]
  engine?: Session['engine']
  skills?: readonly SkillSuggestion[]
  onDraftChange: (draft: string) => void
  onKeyDown: (event: KeyboardEvent<HTMLTextAreaElement>) => void
  onPasteFiles: (files: File[]) => void
  onRemoveAttachment: (id: string) => void
  onSend: () => void
  // Passed while a turn runs, to offer holding the message until it ends.
  onSendWhenIdle?: () => void
  onInterrupt: () => void
  // Counts up when text is put back into the draft from outside.
  restoreSignal?: number
}

type ComposerAttachment = AttachmentPreview

export function MessageComposer({
  draft,
  focusDraft = null,
  focusRequestId = null,
  onFocusRequestHandled,
  actionsSettled = true,
  placeholder,
  messageMovesAvailable = true,
  disabled,
  isSending,
  isProcessingAttachments,
  isMobile,
  keyboardClosed = false,
  canInterrupt,
  isInterrupting = false,
  attachments,
  engine,
  skills = [],
  onDraftChange,
  onKeyDown,
  onPasteFiles,
  onRemoveAttachment,
  onSend,
  onSendWhenIdle,
  onInterrupt,
  restoreSignal = 0,
}: MessageComposerProps) {
  const fileInputRef = useRef<HTMLInputElement>(null)
  const isComposingRef = useRef(false)
  const discardCompositionDraftRef = useRef(false)
  const discardNextCompositionChangeRef = useRef<string | null>(null)
  const handleDraftChange = (value: string) => {
    if (discardCompositionDraftRef.current) return
    if (discardNextCompositionChangeRef.current !== null) {
      const discardedDraft = discardNextCompositionChangeRef.current
      discardNextCompositionChangeRef.current = null
      if (value === discardedDraft) return
    }
    onDraftChange(value)
  }
  const skillCompletion = useSkillCompletion({
    draft,
    engine,
    skills,
    onDraftChange: handleDraftChange,
    onKeyDown,
  })
  const isThin = isMobile && keyboardClosed && attachments.length === 0
  const suggestionsShown = skillCompletion.isOpen && !isThin
  const isSessionConversationActive = useSessionConversationKeyboardActive()
  useDismissableLayer(
    suggestionsShown && isSessionConversationActive,
    skillCompletion.dismiss,
    [skillCompletion.textareaRef, skillCompletion.suggestionsRef],
  )

  // The `focusDraft` already focused, so that a change of form does not focus it
  // again.
  const focusedDraftRef = useRef<string | null>(null)
  useLayoutEffect(() => {
    const textarea = skillCompletion.textareaRef.current
    if (textarea === null) return

    if (isThin) {
      // CSS fixes the height of the one-line form.
      textarea.style.height = ''
      // A press on the row then puts the caret in the text it shows.
      textarea.scrollTop = 0
    } else {
      // Keeps the conversation from resizing, and so scrolling, while the text
      // is measured.
      const { form } = textarea
      if (form !== null) form.style.minHeight = `${String(form.offsetHeight)}px`
      textarea.style.height = 'auto'
      // CSS caps the height, and the cap changes with the phone keyboard.
      textarea.style.height = `${String(textarea.scrollHeight)}px`
      if (form !== null) form.style.minHeight = ''
    }
    if (focusDraft !== draft) {
      focusedDraftRef.current = null
    } else if (focusedDraftRef.current !== draft) {
      focusedDraftRef.current = draft
      textarea.focus()
      textarea.setSelectionRange(draft.length, draft.length)
    }
    // The browser reveals only the caret, which can leave the end of a tall
    // reply below the field.
    if (
      isMobile &&
      document.activeElement === textarea &&
      textarea.selectionStart === draft.length
    ) {
      textarea.scrollTop = textarea.scrollHeight
    }
  }, [draft, focusDraft, isMobile, isThin])

  useLayoutEffect(() => {
    if (focusRequestId === null || !actionsSettled) return
    const textarea = skillCompletion.textareaRef.current
    if (textarea !== null && !disabled && !isMobile) {
      textarea.focus()
    }
    onFocusRequestHandled?.(focusRequestId)
  }, [
    actionsSettled,
    disabled,
    focusRequestId,
    isMobile,
    onFocusRequestHandled,
    skillCompletion.textareaRef,
  ])

  useLayoutEffect(() => {
    const textarea = skillCompletion.textareaRef.current
    // The phone keyboard stays closed.
    if (restoreSignal === 0 || textarea === null || isMobile) return
    textarea.focus()
    textarea.setSelectionRange(textarea.value.length, textarea.value.length)
  }, [isMobile, restoreSignal, skillCompletion.textareaRef])

  const submit = (send: () => void) => {
    if (isComposingRef.current) {
      discardCompositionDraftRef.current = true
      discardNextCompositionChangeRef.current = draft
    }
    send()
    // Sending from the phone closes its keyboard.
    if (isMobile) skillCompletion.textareaRef.current?.blur()
  }

  const handleSubmit = (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault()
    submit(onSend)
  }

  const handlePaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    handleAttachmentPaste(event, onPasteFiles)
  }

  const statusText = isSending
    ? 'Sending…'
    : isProcessingAttachments
      ? 'Preparing attachments…'
      : isInterrupting
        ? 'Interrupting…'
        : undefined
  const sendState = disabled
    ? 'off'
    : (draft.trim() === '' && attachments.length === 0) ||
        isSending ||
        isProcessingAttachments
      ? 'dim'
      : 'on'
  const keyHint = isMobile
    ? undefined
    : `↵ Send · ⇧↵ / ⌥↵ New line${canInterrupt && !isInterrupting ? ' · Esc Interrupt' : ''}`
  const keyHint2 =
    isMobile || !messageMovesAvailable ? undefined : '⌥↑ / ⌥↓ My messages'

  return (
    <form
      className="conversation-composer"
      aria-busy={isProcessingAttachments}
      data-actions-settled={actionsSettled ? 'true' : 'false'}
      data-mobile={isMobile ? 'true' : undefined}
      data-thin={isThin ? 'true' : undefined}
      onSubmit={handleSubmit}
      // The phone keyboard stays up, so that nothing moves under the press.
      onMouseDown={isMobile ? keepFieldFocused : undefined}
    >
      <Composer
        attachments={attachments}
        onRemoveAttachment={onRemoveAttachment}
        onAddAttachments={() => fileInputRef.current?.click()}
        sendState={sendState}
        keyHint={keyHint}
        keyHint2={keyHint2}
        statusText={statusText ?? ''}
        isMobile={isMobile}
        isBusy={isProcessingAttachments}
        trailingAction={
          <>
            {isMobile && canInterrupt ? (
              <Button
                className="mobile-interrupt-button"
                type="button"
                variant="plain"
                aria-label={isInterrupting ? 'Interrupting…' : 'Interrupt'}
                aria-busy={isInterrupting}
                disabled={isInterrupting}
                onClick={onInterrupt}
              >
                <CircleStop aria-hidden="true" size={18} />
              </Button>
            ) : null}
            {onSendWhenIdle === undefined ? null : (
              <Button
                className="composer-when-idle-button"
                type="button"
                variant="plain"
                disabled={sendState !== 'on'}
                onClick={() => {
                  submit(onSendWhenIdle)
                }}
              >
                {isMobile ? (
                  'When idle'
                ) : (
                  <>
                    Send when idle <kbd aria-hidden="true">⌘↵</kbd>
                  </>
                )}
              </Button>
            )}
          </>
        }
      >
        <textarea
          ref={skillCompletion.textareaRef}
          aria-label="Message"
          placeholder={placeholder}
          value={draft}
          onChange={skillCompletion.handleChange}
          onCompositionStart={() => {
            isComposingRef.current = true
            discardNextCompositionChangeRef.current = null
          }}
          onCompositionEnd={() => {
            isComposingRef.current = false
            discardCompositionDraftRef.current = false
          }}
          onSelect={skillCompletion.handleSelect}
          onKeyDown={skillCompletion.handleKeyDown}
          onPaste={handlePaste}
          disabled={disabled}
          rows={isMobile ? 1 : 2}
          {...skillCompletionTextareaAttributes({
            isOpen: suggestionsShown,
            id: skillCompletion.suggestionsId,
            selectedIndex: skillCompletion.selectedSkillIndex,
          })}
        />
        {suggestionsShown ? (
          <SkillSuggestionList
            ref={skillCompletion.suggestionsRef}
            id={skillCompletion.suggestionsId}
            completion={skillCompletion.completion}
            skills={skillCompletion.matchingSkills}
            selectedIndex={skillCompletion.selectedSkillIndex}
            onSelect={skillCompletion.selectSkill}
          />
        ) : null}
        {isThin && draft !== '' ? (
          // A textarea cannot end its text with an ellipsis.
          <div className="composer-thin-text" aria-hidden="true">
            {draft.replaceAll('\n', ' ')}
          </div>
        ) : null}
      </Composer>
      <input
        ref={fileInputRef}
        type="file"
        hidden
        multiple
        onChange={(event) => {
          handleAttachmentFileInputChange(
            event,
            onPasteFiles,
            skillCompletion.textareaRef.current,
          )
        }}
      />
    </form>
  )
}
