import { act, type KeyboardEvent, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { MessageComposer } from '#components/message-composer'
import { SessionTabHarness } from '#components/session-view-tab-fixtures.test'
import type { SkillSuggestion } from '#types'

let container: HTMLDivElement
let root: Root | null = null

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

function setTextareaValue(
  textarea: HTMLTextAreaElement,
  value: string,
  cursor = value.length,
) {
  act(() => {
    const valueSetter = Reflect.getOwnPropertyDescriptor(
      textarea.constructor.prototype,
      'value',
    )?.set
    if (valueSetter !== undefined) Reflect.apply(valueSetter, textarea, [value])
    textarea.setSelectionRange(cursor, cursor)
    textarea.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

function ComposerHarness({
  isMobile = false,
  canInterrupt = false,
  isInterrupting = false,
  isProcessingAttachments = false,
  engine,
  skills = [],
  initialDraft = '',
  onSend = () => undefined,
  onKeyDown = () => undefined,
  onPasteFiles = () => undefined,
  onRemoveAttachment = () => undefined,
  onInterrupt = () => undefined,
}: {
  isMobile?: boolean
  canInterrupt?: boolean
  isInterrupting?: boolean
  isProcessingAttachments?: boolean
  engine?: 'claude' | 'codex'
  skills?: readonly SkillSuggestion[]
  initialDraft?: string
  onSend?: () => void
  onKeyDown?: (event: KeyboardEvent<HTMLTextAreaElement>) => void
  onPasteFiles?: (files: File[]) => void
  onRemoveAttachment?: (id: string) => void
  onInterrupt?: () => void
}) {
  const [draft, setDraft] = useState(initialDraft)
  return (
    <MessageComposer
      draft={draft}
      placeholder="Message session"
      disabled={false}
      isSending={false}
      isProcessingAttachments={isProcessingAttachments}
      isMobile={isMobile}
      engine={engine}
      skills={skills}
      canInterrupt={canInterrupt}
      isInterrupting={isInterrupting}
      attachments={[]}
      onDraftChange={setDraft}
      onKeyDown={onKeyDown}
      onPasteFiles={onPasteFiles}
      onRemoveAttachment={onRemoveAttachment}
      onSend={onSend}
      onInterrupt={onInterrupt}
    />
  )
}

function renderFreshComposer(
  props: Parameters<typeof ComposerHarness>[0],
  withSessionTabs = false,
) {
  act(() => root?.unmount())
  root = createRoot(container)
  act(() => {
    const composer = <ComposerHarness {...props} />
    root?.render(
      withSessionTabs ? (
        <SessionTabHarness>{composer}</SessionTabHarness>
      ) : (
        composer
      ),
    )
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<ComposerHarness />)
  })
})

const skillSuggestions: SkillSuggestion[] = [
  { name: 'design-flow', description: 'Help shape a design.' },
  { name: 'debug-flow', description: 'Investigate and fix errors.' },
]
const pluginSkillSuggestions: SkillSuggestion[] = [
  { name: 'sample-tools:export-digest', description: 'Export a digest.' },
]

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it.each([
  { layout: 'desktop', isMobile: false, expectedRows: 2 },
  { layout: 'iPhone', isMobile: true, expectedRows: 1 },
])(
  '$layout composer starts with $expectedRows row(s)',
  ({ isMobile, expectedRows }) => {
    act(() => {
      root?.render(<ComposerHarness isMobile={isMobile} />)
    })

    const snapshot = () => ({
      rows: requireElement(
        container.querySelector<HTMLTextAreaElement>('textarea'),
      ).rows,
    })
    expect(snapshot()).toEqual({ rows: expectedRows })
  },
)

it('disables message sending while attachments are being prepared', () => {
  renderFreshComposer({
    isProcessingAttachments: true,
    initialDraft: 'Inspect this photo.',
  })

  const snapshot = () => {
    const sendButton = requireElement(
      container.querySelector<HTMLButtonElement>('[aria-label="Send message"]'),
    )
    return {
      disabled: sendButton.disabled,
      formBusy: sendButton.form?.getAttribute('aria-busy'),
      status: container.querySelector('[role="status"]')?.textContent,
    }
  }
  expect(snapshot()).toEqual({
    disabled: true,
    formBusy: 'true',
    status: 'Preparing attachments…',
  })
})

it('keeps an empty draft unsendable while enabling a nonempty draft', () => {
  renderFreshComposer({})

  const sendButton = requireElement(
    container.querySelector<HTMLButtonElement>('[aria-label="Send message"]'),
  )
  const emptyDraftDisabled = sendButton.disabled
  setTextareaValue(
    requireElement(container.querySelector<HTMLTextAreaElement>('textarea')),
    'A sample message',
  )

  const snapshot = () => ({
    emptyDraftDisabled,
    nonemptyDraftDisabled: sendButton.disabled,
  })
  expect(snapshot()).toEqual({
    emptyDraftDisabled: true,
    nonemptyDraftDisabled: false,
  })
})

it('shows desktop and mobile interrupt progress while the request is pending', () => {
  const onInterrupt = vi.fn()
  renderFreshComposer({ canInterrupt: true, isInterrupting: true, onInterrupt })
  const desktop = {
    hint: container.querySelector('[role="status"]')?.textContent,
    keyHint: container.querySelector('.composer-key-hint')?.textContent,
    keyHint2: container.querySelector('.composer-key-hint2')?.textContent,
    buttonCount: container.querySelectorAll('.mobile-interrupt-button').length,
  }

  renderFreshComposer({
    canInterrupt: true,
    isInterrupting: true,
    isMobile: true,
    onInterrupt,
  })
  const button = container.querySelector<HTMLButtonElement>(
    '.mobile-interrupt-button',
  )
  const mobile = {
    label: button?.getAttribute('aria-label'),
    busy: button?.getAttribute('aria-busy'),
    disabled: button?.disabled,
  }
  act(() => button?.click())

  const snapshot = () => ({
    desktop,
    mobile,
    repeatCalls: onInterrupt.mock.calls,
  })
  expect(snapshot()).toEqual({
    desktop: {
      hint: 'Interrupting…',
      keyHint: '↵ Send · ⇧↵ / ⌥↵ New line',
      keyHint2: '⌥↑ / ⌥↓ My messages',
      buttonCount: 0,
    },
    mobile: { label: 'Interrupting…', busy: 'true', disabled: true },
    repeatCalls: [],
  })
})

it('grows with the draft and scrolls after reaching half the viewport', () => {
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  let scrollHeight = 120
  Object.defineProperty(textarea, 'scrollHeight', {
    configurable: true,
    get: () => scrollHeight,
  })
  setTextareaValue(textarea, 'A short message')

  const maxHeight = Number.parseFloat(
    window.getComputedStyle(textarea).maxHeight,
  )
  const snapshotHeight = () => ({
    maxHeight,
    height: Math.round(textarea.getBoundingClientRect().height),
    overflowY: window.getComputedStyle(textarea).overflowY,
  })
  const underCap = snapshotHeight()
  scrollHeight = 500
  setTextareaValue(textarea, 'A much longer message')
  const atCap = snapshotHeight()

  const snapshot = () => ({ underCap, atCap })
  expect(snapshot()).toEqual({
    underCap: {
      maxHeight,
      height: 120,
      overflowY: 'auto',
    },
    atCap: {
      maxHeight,
      height: Math.round(maxHeight),
      overflowY: 'auto',
    },
  })
})

it('submits the message when the send button is clicked', () => {
  const onSend = vi.fn()
  act(() => {
    root?.render(<ComposerHarness onSend={onSend} />)
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Send from the button')
  let defaultPrevented = false
  const recordSubmit = (event: Event) => {
    defaultPrevented = event.defaultPrevented
  }
  window.addEventListener('submit', recordSubmit)
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>('[aria-label="Send message"]'),
    ).click()
  })
  window.removeEventListener('submit', recordSubmit)

  const snapshot = () => ({
    defaultPrevented,
    sendCalls: onSend.mock.calls,
  })
  expect(snapshot()).toEqual({
    defaultPrevented: true,
    sendCalls: [[]],
  })
})

it('passes pasted files to the attachment handler and prevents text insertion', () => {
  const onPasteFiles = vi.fn()
  act(() => {
    root?.render(<ComposerHarness onPasteFiles={onPasteFiles} />)
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const file = new File(['image'], 'clipboard.png', { type: 'image/png' })
  const event = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'clipboardData', {
    value: { files: [file] },
  })
  act(() => {
    void textarea.dispatchEvent(event)
  })

  const snapshot = () => ({
    defaultPrevented: event.defaultPrevented,
    files: onPasteFiles.mock.calls,
  })
  expect(snapshot()).toEqual({
    defaultPrevented: true,
    files: [[[file]]],
  })
})

it('shows no tooltip on the + button', () => {
  const button = requireElement(
    container.querySelector('[aria-label="Add attachment"]'),
  )

  const snapshot = () => ({ title: button.getAttribute('title') })
  expect(snapshot()).toEqual({ title: null })
})

it('opens a multi-file picker and sends selected files to the attachment handler', () => {
  const onPasteFiles = vi.fn()
  renderFreshComposer({ onPasteFiles })
  const fileInput = requireElement(
    container.querySelector<HTMLInputElement>('input[type="file"]'),
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  const pickerClick = vi.spyOn(fileInput, 'click').mockImplementation(() => {})
  const files = [
    new File(['first image'], 'first.png', { type: 'image/png' }),
    new File(['second image'], 'second.png', { type: 'image/png' }),
  ]
  Object.defineProperty(fileInput, 'files', {
    configurable: true,
    value: files,
  })
  let inputValue = ''
  Object.defineProperty(fileInput, 'value', {
    configurable: true,
    get: () => inputValue,
    set: (value: string) => {
      inputValue = value
    },
  })
  let firstResetValue = 'unset'
  let firstSelectionFocused = false

  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '[aria-label="Add attachment"]',
      ),
    ).click()
    inputValue = 'C:\\fakepath\\first.png'
    fileInput.dispatchEvent(new Event('change', { bubbles: true }))
    firstResetValue = fileInput.value
    firstSelectionFocused = document.activeElement === textarea
    inputValue = 'C:\\fakepath\\first.png'
    fileInput.dispatchEvent(new Event('change', { bubbles: true }))
  })

  const snapshot = () => ({
    pickerClicks: pickerClick.mock.calls,
    multiple: fileInput.multiple,
    hidden: fileInput.hidden,
    firstSelectionFocused,
    focusAfterSelection: document.activeElement === textarea,
    selectedFiles: onPasteFiles.mock.calls,
    firstResetValue,
    inputValue: fileInput.value,
  })
  expect(snapshot()).toEqual({
    pickerClicks: [[]],
    multiple: true,
    hidden: true,
    firstSelectionFocused: true,
    focusAfterSelection: true,
    selectedFiles: [[files], [files]],
    firstResetValue: '',
    inputValue: '',
  })
})

it('removes an attachment when its remove button is clicked', () => {
  const onRemoveAttachment = vi.fn()
  act(() => {
    root?.render(
      <MessageComposer
        draft=""
        placeholder="Message session"
        disabled={false}
        isSending={false}
        isProcessingAttachments={false}
        isMobile={false}
        canInterrupt={false}
        attachments={[
          {
            id: 'attachment-1',
            name: 'clipboard.png',
            size: 7,
            previewUrl: null,
          },
        ]}
        onDraftChange={() => undefined}
        onKeyDown={() => undefined}
        onPasteFiles={() => undefined}
        onRemoveAttachment={onRemoveAttachment}
        onSend={() => undefined}
        onInterrupt={() => undefined}
      />,
    )
  })
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '[aria-label="Remove clipboard.png"]',
      ),
    ).click()
  })

  expect(onRemoveAttachment.mock.calls).toEqual([['attachment-1']])
})

it('shows the size of a non-image attachment', () => {
  act(() => {
    root?.render(
      <MessageComposer
        draft=""
        placeholder="Message session"
        disabled={false}
        isSending={false}
        isProcessingAttachments={false}
        isMobile={false}
        canInterrupt={false}
        attachments={[
          {
            id: 'attachment-1',
            name: 'design-mock.html',
            size: 12 * 1024 * 1024,
            previewUrl: null,
          },
        ]}
        onDraftChange={() => undefined}
        onKeyDown={() => undefined}
        onPasteFiles={() => undefined}
        onRemoveAttachment={() => undefined}
        onSend={() => undefined}
        onInterrupt={() => undefined}
      />,
    )
  })

  const snapshot = () => ({
    name: container.querySelector('.composer-attachment-name')?.textContent,
    size: container.querySelector('.composer-attachment-size')?.textContent,
  })
  expect(snapshot()).toEqual({
    name: 'design-mock.html',
    size: '12 MiB',
  })
})

it('shows the byte size of a small non-image attachment', () => {
  act(() => {
    root?.render(
      <MessageComposer
        draft=""
        placeholder="Message session"
        disabled={false}
        isSending={false}
        isProcessingAttachments={false}
        isMobile={false}
        canInterrupt={false}
        attachments={[
          {
            id: 'attachment-1',
            name: 'sample.txt',
            size: 512,
            previewUrl: null,
          },
        ]}
        onDraftChange={() => undefined}
        onKeyDown={() => undefined}
        onPasteFiles={() => undefined}
        onRemoveAttachment={() => undefined}
        onSend={() => undefined}
        onInterrupt={() => undefined}
      />,
    )
  })

  const snapshot = () =>
    container.querySelector('.composer-attachment-size')?.textContent
  expect(snapshot()).toEqual('512 B')
})

it('shows Claude skill suggestions after a slash following whitespace', () => {
  renderFreshComposer({
    engine: 'claude',
    skills: skillSuggestions,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Explain /des')

  const snapshot = () => ({
    options: Array.from(container.querySelectorAll('[role="option"]')).map(
      (option) => option.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    options: ['/design-flowHelp shape a design.'],
  })
})

it.each([
  {
    caseName: 'from the part after its prefix',
    query: '/export',
  },
  {
    caseName: 'when typed with its prefix',
    query: '/sample-tools:export',
  },
])('suggests a plugin skill $caseName', ({ query }) => {
  renderFreshComposer({ engine: 'claude', skills: pluginSkillSuggestions })
  setTextareaValue(
    requireElement(container.querySelector<HTMLTextAreaElement>('textarea')),
    query,
  )

  const snapshot = () =>
    Array.from(container.querySelectorAll('[role="option"]')).map(
      (option) => option.textContent,
    )
  expect(snapshot()).toEqual(['/sample-tools:export-digestExport a digest.'])
})

it('inserts the full plugin-prefixed name for a suffix match', () => {
  renderFreshComposer({
    engine: 'claude',
    skills: pluginSkillSuggestions,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, '/export')
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>('[role="option"]'),
    ).click()
  })

  const snapshot = () => ({
    draft: textarea.value,
    options: container.querySelectorAll('[role="option"]').length,
  })
  expect(snapshot()).toEqual({
    draft: '/sample-tools:export-digest ',
    options: 0,
  })
})

it('lists full-name matches before suffix matches', () => {
  renderFreshComposer({
    engine: 'claude',
    skills: [
      { name: 'reporting:alpha-digest', description: 'Suffix match.' },
      { name: 'alpha-tools:build-digest', description: 'Full-name match.' },
    ],
  })
  setTextareaValue(
    requireElement(container.querySelector<HTMLTextAreaElement>('textarea')),
    '/alpha',
  )

  const snapshot = () =>
    Array.from(container.querySelectorAll('[role="option"]')).map(
      (option) => option.textContent,
    )
  expect(snapshot()).toEqual([
    '/alpha-tools:build-digestFull-name match.',
    '/reporting:alpha-digestSuffix match.',
  ])
})

it('inserts the selected skill while preserving surrounding text', () => {
  renderFreshComposer({
    engine: 'claude',
    isMobile: true,
    skills: skillSuggestions,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Explain /des today', 'Explain /des'.length)
  const option = requireElement(
    container.querySelector<HTMLButtonElement>('[role="option"]'),
  )

  act(() => {
    option.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
    option.click()
  })

  const snapshot = () => ({
    draft: textarea.value,
    cursor: textarea.selectionStart,
    options: container.querySelectorAll('[role="option"]').length,
  })
  expect(snapshot()).toEqual({
    draft: 'Explain /design-flow today',
    cursor: 20,
    options: 0,
  })
})

it('selects a Codex skill with the dollar trigger by keyboard', () => {
  renderFreshComposer({
    engine: 'codex',
    skills: skillSuggestions,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Check $de')
  act(() => {
    textarea.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'ArrowDown',
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  act(() => {
    textarea.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Enter',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  const snapshot = () => ({
    draft: textarea.value,
    options: container.querySelectorAll('[role="option"]').length,
  })
  expect(snapshot()).toEqual({
    draft: 'Check $debug-flow ',
    options: 0,
  })
})

it('selects the final skill with ArrowUp and Tab', () => {
  renderFreshComposer({
    engine: 'codex',
    skills: skillSuggestions,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Check $de')
  act(() => {
    textarea.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'ArrowUp',
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  act(() => {
    textarea.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Tab',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  const snapshot = () => ({
    draft: textarea.value,
    options: container.querySelectorAll('[role="option"]').length,
  })
  expect(snapshot()).toEqual({
    draft: 'Check $debug-flow ',
    options: 0,
  })
})

it.each([
  {
    reason: 'Codex slash commands',
    engine: 'codex' as const,
    skills: skillSuggestions,
    draft: 'Run /de',
  },
  {
    reason: 'a missing transcript catalog',
    engine: 'claude' as const,
    skills: [],
    draft: 'Run /de',
  },
])('does not show suggestions for $reason', ({ engine, skills, draft }) => {
  renderFreshComposer({ engine, skills })
  setTextareaValue(
    requireElement(container.querySelector<HTMLTextAreaElement>('textarea')),
    draft,
  )

  const snapshot = () => ({
    suggestions: container.querySelectorAll('[role="option"]').length,
  })
  expect(snapshot()).toEqual({ suggestions: 0 })
})

it('dismisses an open skill list with Escape', () => {
  const onKeyDown = vi.fn<(event: KeyboardEvent<HTMLTextAreaElement>) => void>()
  renderFreshComposer({
    engine: 'claude',
    skills: skillSuggestions,
    canInterrupt: true,
    onKeyDown,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Run /de')
  act(() => {
    textarea.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  const snapshot = () => ({
    visibleOptions: container.querySelectorAll('[role="option"]').length,
    forwardedKeys: onKeyDown.mock.calls.map(([event]) => event.key),
  })
  expect(snapshot()).toEqual({ visibleOptions: 0, forwardedKeys: [] })
})

it('leaves skill suggestions open when Escape is pressed on a web UI tab', () => {
  renderFreshComposer(
    {
      engine: 'claude',
      skills: skillSuggestions,
    },
    true,
  )
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, 'Run /de')
  const webUiTab = requireElement(
    container.querySelector<HTMLButtonElement>('#session-view-tab-web-ui-1'),
  )
  act(() => {
    webUiTab.click()
  })

  const event = new KeyboardEvent('keydown', {
    key: 'Escape',
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    document.body.dispatchEvent(event)
  })

  const snapshot = () => ({
    visibleOptions: container.querySelectorAll('[role="option"]').length,
    defaultPrevented: event.defaultPrevented,
  })
  expect(snapshot()).toEqual({ visibleOptions: 2, defaultPrevented: false })
})

it('does not restore an old cursor after selecting an unchanged skill', () => {
  renderFreshComposer({
    engine: 'claude',
    skills: skillSuggestions,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, '/design-flow today', '/design-flow'.length)

  const option = requireElement(
    container.querySelector<HTMLButtonElement>('[role="option"]'),
  )
  act(() => {
    option.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
    option.click()
  })
  setTextareaValue(textarea, '/design-flow! today', '/design-flow!'.length)

  const snapshot = () => ({
    draft: textarea.value,
    cursor: textarea.selectionStart,
  })
  expect(snapshot()).toEqual({
    draft: '/design-flow! today',
    cursor: '/design-flow!'.length,
  })
})

it('selects a matching skill after the caret moves to a narrower query', () => {
  const onKeyDown = vi.fn()
  renderFreshComposer({
    engine: 'codex',
    skills: skillSuggestions,
    onKeyDown,
  })
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('textarea'),
  )
  setTextareaValue(textarea, '$d then $deb', '$d'.length)
  act(() => {
    textarea.setSelectionRange('$d'.length, '$d'.length)
    textarea.dispatchEvent(new Event('select', { bubbles: true }))
  })
  const initialOptions = container.querySelectorAll('[role="option"]').length
  act(() => {
    textarea.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'ArrowDown',
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  act(() => {
    textarea.focus()
    textarea.setSelectionRange('$d then $deb'.length, '$d then $deb'.length)
    textarea.dispatchEvent(new Event('select', { bubbles: true }))
    document.dispatchEvent(new Event('selectionchange'))
  })
  act(() => {
    textarea.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Enter',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  const snapshot = () => ({
    initialOptions,
    draft: textarea.value,
    delegatedKeydowns: onKeyDown.mock.calls.length,
    suggestions: container.querySelectorAll('[role="option"]').length,
  })
  expect(snapshot()).toEqual({
    initialOptions: 2,
    draft: '$d then $debug-flow ',
    delegatedKeydowns: 0,
    suggestions: 0,
  })
})
