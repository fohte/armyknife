import type { ComponentProps } from 'react'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { sessionBubbleIcon } from '#components/session-reference-state'
import {
  TitleReferences,
  titleWithReferences,
} from '#components/title-reference-fixtures.test'
import { TodoCard } from '#components/todo-card'
import type { SessionLinkTarget } from '#types'

const { optimizeImageAttachmentMock } = vi.hoisted(() => ({
  optimizeImageAttachmentMock: vi.fn<(file: File) => Promise<File>>(),
}))

vi.mock('#lib/image-attachment', () => ({
  optimizeImageAttachment: optimizeImageAttachmentMock,
}))

type Props = ComponentProps<typeof TodoCard>

const linkedSessionId = '11111111-1111-4111-8111-111111111111'
const linkedSession: SessionLinkTarget = {
  id: linkedSessionId,
  repo: 'example/toolkit',
  task: null,
  title: 'Inspect the retry path',
}
const linkedSessionMarkup = `<a class="reference-link" href="?session=${linkedSessionId}&amp;screen=conversation" rel="noopener noreferrer" target="_blank" id="[generated]"><svg role="img" aria-label="Stopped" class="reference-link-icon" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="color: var(--aw-color-neutral);"><path d="${sessionBubbleIcon}"></path></svg><span class="reference-link-title">Inspect the retry path</span></a>`
const onSelectSession = vi.fn<(id: string) => void>()

let container: HTMLDivElement
let root: Root | null = null

function props(overrides: Partial<Props> = {}): Props {
  return {
    sessionId: crypto.randomUUID(),
    title: 'Check the updated layout on a phone',
    detail: 'Confirm the action stays visible on a small screen.',
    resolution: null,
    onResolve: vi.fn(() => Promise.resolve(true)),
    onFold: vi.fn(() => Promise.resolve(true)),
    ...overrides,
  }
}

it('opens a folded to-do and preserves its added-folded marker', async () => {
  const onFold = vi.fn<(folded: boolean) => Promise<boolean>>(() =>
    Promise.resolve(true),
  )
  renderCard(props({ folded: true, addedFolded: true, onFold }))

  await clickAndFlushFold(
    requireElement(
      container.querySelector<HTMLButtonElement>('.chat-todo-folded-row'),
    ),
  )

  expect(readFoldedTodoCardState(onFold.mock.calls)).toEqual({
    label: 'To-do · later · set by the session',
    title: 'Check the updated layout on a phone',
    expanded: 'false',
    call: [[false]],
  })
})

function readFoldedTodoCardState(calls: [boolean][]) {
  return {
    label: container.querySelector('.chat-todo-folded-label')?.textContent,
    title: container.querySelector('.chat-todo-folded-title')?.textContent,
    expanded: container
      .querySelector('.chat-todo-folded-row')
      ?.getAttribute('aria-expanded'),
    call: calls,
  }
}

it('folds a pending to-do from its heading', async () => {
  const onFold = vi.fn<(folded: boolean) => Promise<boolean>>(() =>
    Promise.resolve(true),
  )
  renderCard(props({ onFold }))

  await clickAndFlushFold(
    requireElement(
      container.querySelector<HTMLButtonElement>('.chat-todo-fold-button'),
    ),
  )

  expect(onFold.mock.calls).toEqual([[true]])
})

it('disables fold controls until the update settles', async () => {
  let resolveFold: (succeeded: boolean) => void = () => {}
  const pendingFold = new Promise<boolean>((resolve) => {
    resolveFold = resolve
  })
  const onFold = vi.fn<(folded: boolean) => Promise<boolean>>(() => pendingFold)
  renderCard(props({ onFold }))

  const unfoldedControl = requireElement(
    container.querySelector<HTMLButtonElement>('.chat-todo-fold-button'),
  )
  await act(async () => {
    await userEvent.click(unfoldedControl)
  })
  const unfoldedControlDisabled = unfoldedControl.disabled

  renderCard(props({ folded: true, onFold }))
  const foldedControl = requireElement(
    container.querySelector<HTMLButtonElement>('.chat-todo-folded-row'),
  )
  const foldedControlDisabled = foldedControl.disabled
  const callsDuringRequest = onFold.mock.calls

  await act(async () => {
    resolveFold(true)
    await pendingFold
  })
  const foldedControlDisabledAfter = requireElement(
    container.querySelector<HTMLButtonElement>('.chat-todo-folded-row'),
  ).disabled

  expect(
    foldControlState(
      unfoldedControlDisabled,
      foldedControlDisabled,
      callsDuringRequest,
      foldedControlDisabledAfter,
    ),
  ).toEqual({
    unfoldedControlDisabled: true,
    foldedControlDisabled: true,
    callsDuringRequest: [[true]],
    foldedControlDisabledAfter: false,
  })
})

function foldControlState(
  unfoldedControlDisabled: boolean,
  foldedControlDisabled: boolean,
  callsDuringRequest: [boolean][],
  foldedControlDisabledAfter: boolean,
) {
  return {
    unfoldedControlDisabled,
    foldedControlDisabled,
    callsDuringRequest,
    foldedControlDisabledAfter,
  }
}

async function clickAndFlushFold(button: HTMLButtonElement) {
  await act(async () => {
    await userEvent.click(button)
    await Promise.resolve()
  })
}

function renderCard(cardProps: Props) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[linkedSession]}
        onSelectSession={onSelectSession}
      >
        <TodoCard {...cardProps} />
      </MarkdownSessionLinksProvider>,
    )
  })
}

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

function setTextareaValue(textarea: HTMLTextAreaElement, value: string) {
  act(() => {
    const valueSetter = Reflect.getOwnPropertyDescriptor(
      textarea.constructor.prototype,
      'value',
    )?.set
    if (valueSetter !== undefined) Reflect.apply(valueSetter, textarea, [value])
    textarea.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

function normalizeBaseUiMarkup(markup: string | undefined) {
  return markup
    ?.replace(/ id="base-ui-[^"]+"/g, ' id="[generated]"')
    .replace(/\sdata-base-ui-[\w-]+=""/g, '')
}

async function pasteImage(textarea: HTMLTextAreaElement, file: File) {
  const event = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'clipboardData', { value: { files: [file] } })
  await act(async () => {
    textarea.dispatchEvent(event)
    await new Promise((resolve) => setTimeout(resolve, 10))
  })
}

async function dropImage(textarea: HTMLTextAreaElement, file: File) {
  const event = new Event('drop', { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'dataTransfer', {
    value: { types: ['Files'], files: [file], dropEffect: 'none' },
  })
  await act(async () => {
    textarea.dispatchEvent(event)
    await new Promise((resolve) => setTimeout(resolve, 10))
  })
  return event
}

function dispatchFileDragEvent(
  textarea: HTMLTextAreaElement,
  type: 'dragenter' | 'dragleave',
) {
  const event = new Event(type, { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'dataTransfer', {
    value: { types: ['Files'], files: [] },
  })
  act(() => {
    textarea.dispatchEvent(event)
  })
  return event
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  onSelectSession.mockReset()
  optimizeImageAttachmentMock.mockReset()
  optimizeImageAttachmentMock.mockImplementation((file) =>
    Promise.resolve(file),
  )
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:todo-image')
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('shows a pending task with optional detail and a completion action', () => {
  renderCard(props())

  const snapshot = () => ({
    status: container.querySelector('h2')?.textContent,
    title: container.querySelector('h3')?.textContent,
    detail: container.querySelector('.chat-todo-detail')?.textContent,
    commentLabel: container.querySelector('label')?.textContent,
    commentDisabled:
      container.querySelector<HTMLTextAreaElement>('.chat-todo-comment')
        ?.disabled,
    button: Array.from(
      container.querySelectorAll<HTMLButtonElement>('.chat-todo-footer button'),
      (button) => ({ text: button.textContent, disabled: button.disabled }),
    ),
  })

  expect(snapshot()).toEqual({
    status: 'To-do · pending',
    title: 'Check the updated layout on a phone',
    detail: 'Confirm the action stays visible on a small screen.',
    commentLabel: 'Comment (optional)',
    commentDisabled: false,
    button: [
      { text: 'Mark done', disabled: false },
      { text: 'Reject', disabled: false },
    ],
  })
})

it('shows the comment drop target while files are dragged over the comment', () => {
  renderCard(props())
  const textarea = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )

  const dragEnter = dispatchFileDragEvent(textarea, 'dragenter')
  const targetAfterEnter =
    container.querySelector('.chat-card-comment-drop-zone .file-drop-indicator')
      ?.textContent ?? null
  const dragLeave = dispatchFileDragEvent(textarea, 'dragleave')
  const targetAfterLeave =
    container.querySelector('.chat-card-comment-drop-zone .file-drop-indicator')
      ?.textContent ?? null

  const snapshot = () => ({
    dragEnterPrevented: dragEnter.defaultPrevented,
    dragLeavePrevented: dragLeave.defaultPrevented,
    targetAfterEnter,
    targetAfterLeave,
  })
  expect(snapshot()).toEqual({
    dragEnterPrevented: true,
    dragLeavePrevented: false,
    targetAfterEnter: 'Drop files to attach',
    targetAfterLeave: null,
  })
})

it('does not offer to expand detail that fits in two lines', () => {
  renderCard(props({ detail: 'First line.\nSecond line.' }))

  const snapshot = () => ({
    detail: container.querySelector('.chat-todo-detail .markdown-message')
      ?.textContent,
    toggle: container.querySelector('.collapsible-text__toggle')?.textContent,
  })

  expect(snapshot()).toEqual({
    detail: 'First line.\nSecond line.',
    toggle: undefined,
  })
})

it('renders task detail and completion comments as markdown', () => {
  renderCard(
    props({
      detail: `Review ${linkedSessionId}, **the preview**, and [read the guide](https://example.test).`,
    }),
  )
  const detail = container.querySelector(
    '.chat-todo-detail .markdown-message',
  )?.innerHTML
  const detailLink = requireElement(
    container.querySelector<HTMLAnchorElement>('.chat-todo-detail a'),
  )
  act(() => {
    detailLink.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })
  renderCard(
    props({
      resolution: 'completed',
      defaultComment: `The ${linkedSessionId} [preview](https://example.test) is **ready**.`,
    }),
  )
  const completionLink = requireElement(
    container.querySelector<HTMLAnchorElement>(
      '.chat-todo-completed-comment a',
    ),
  )
  act(() => {
    completionLink.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })

  const snapshot = () => ({
    detail: normalizeBaseUiMarkup(detail),
    completionComment: normalizeBaseUiMarkup(
      container.querySelector('.chat-todo-completed-comment')?.innerHTML,
    ),
    selectedSessions: onSelectSession.mock.calls.map(([id]) => id),
  })

  expect(snapshot()).toEqual({
    detail: `<p>Review ${linkedSessionMarkup}, <strong>the preview</strong>, and <a href="https://example.test" target="_blank" rel="noopener noreferrer">read the guide</a>.</p>`,
    completionComment: `<p>The ${linkedSessionMarkup} <a href="https://example.test" target="_blank" rel="noopener noreferrer">preview</a> is <strong>ready</strong>.</p>`,
    selectedSessions: [linkedSessionId, linkedSessionId],
  })
})

it('shows a saved image in the completed comment', () => {
  renderCard(
    props({
      resolution: 'completed',
      defaultComment: '![Sample screenshot](/api/images/fixture-image.png)',
    }),
  )

  expect(
    container.querySelector('.chat-todo-completed-comment')?.innerHTML,
  ).toBe(
    '<p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge Sample screenshot"><img class="chat-user-image" alt="Sample screenshot" loading="lazy" decoding="async" src="/api/images/fixture-image.png"></button></p>',
  )
})

it('expands and collapses long detail', async () => {
  container.style.width = '240px'
  renderCard(
    props({
      detail: Array.from(
        { length: 10 },
        () => 'Keep each section readable when the screen is narrow.',
      ).join(' '),
    }),
  )

  const detail = requireElement(
    container.querySelector<HTMLDivElement>(
      '.chat-todo-detail .collapsible-text__content',
    ),
  )
  const toggle = requireElement(
    container.querySelector<HTMLButtonElement>('.collapsible-text__toggle'),
  )
  const collapsedHeight = detail.getBoundingClientRect().height
  const firstToggle = {
    label: toggle.textContent,
    expanded: toggle.getAttribute('aria-expanded'),
  }
  await act(async () => {
    await userEvent.click(toggle)
  })
  const expandedHeight = detail.getBoundingClientRect().height
  const expandedToggle = {
    label: toggle.textContent,
    expanded: toggle.getAttribute('aria-expanded'),
  }
  await act(async () => {
    await userEvent.click(toggle)
  })

  const snapshot = () => ({
    collapsedHeightAfterClose: detail.getBoundingClientRect().height,
    expandedHeightGreaterThanCollapsed: expandedHeight > collapsedHeight,
    firstToggle,
    expandedToggle,
    finalToggle: {
      label: toggle.textContent,
      expanded: toggle.getAttribute('aria-expanded'),
    },
  })

  expect(snapshot()).toEqual({
    collapsedHeightAfterClose: collapsedHeight,
    expandedHeightGreaterThanCollapsed: true,
    firstToggle: {
      label: 'Show more',
      expanded: 'false',
    },
    expandedToggle: {
      label: 'Show less',
      expanded: 'true',
    },
    finalToggle: {
      label: 'Show more',
      expanded: 'false',
    },
  })
})

it('sends a trimmed optional comment and keeps the task as completed', async () => {
  const onResolve = vi.fn<Props['onResolve']>(() => Promise.resolve(true))
  renderCard(props({ onResolve }))
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  setTextareaValue(comment, '  The layout looks good.  ')
  await act(async () => {
    requireElement(
      container.querySelector<HTMLButtonElement>('.chat-todo-footer button'),
    ).click()
    await new Promise((resolve) => setTimeout(resolve, 100))
  })

  const snapshot = () => ({
    resolveCalls: onResolve.mock.calls,
    status: container.querySelector('h2')?.textContent,
    title: container.querySelector('h3')?.textContent,
    completionComment: container.querySelector('.chat-todo-completed-comment')
      ?.textContent,
    commentInput: container.querySelector('.chat-todo-comment') !== null,
    buttonCount: container.querySelectorAll('.chat-todo-footer button').length,
  })

  expect(snapshot()).toEqual({
    resolveCalls: [['completed', 'The layout looks good.']],
    status: 'To-do · done',
    title: 'Check the updated layout on a phone',
    completionComment: 'The layout looks good.',
    commentInput: false,
    buttonCount: 0,
  })
})

it('restores a task comment after reload and clears it after resolving', async () => {
  const sessionId = crypto.randomUUID()
  const seq = 42
  const storageKey = `agent-watch-web:card-draft:${JSON.stringify([
    'todo',
    sessionId,
    seq,
    'comment',
  ])}`
  const onResolve = vi.fn<Props['onResolve']>(() => Promise.resolve(true))
  const cardProps = props({ sessionId, seq, onResolve })
  renderCard(cardProps)
  setTextareaValue(
    requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
    ),
    'The page works at narrow widths.',
  )
  const storedDraftBeforeReload = window.localStorage.getItem(storageKey)
  act(() => {
    root?.unmount()
  })
  root = null
  renderCard(cardProps)

  const restoredComment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  const persistedBeforeSend = restoredComment.value
  await act(async () => {
    requireElement(
      container.querySelector<HTMLButtonElement>('.chat-todo-footer button'),
    ).click()
    await new Promise((resolve) => setTimeout(resolve, 100))
  })

  const snapshot = () => ({
    restoredComment: persistedBeforeSend,
    resolveCalls: onResolve.mock.calls,
    storedDraftBeforeReload,
    storedDraft: window.localStorage.getItem(storageKey),
  })

  expect(snapshot()).toEqual({
    restoredComment: 'The page works at narrow widths.',
    resolveCalls: [['completed', 'The page works at narrow widths.']],
    storedDraftBeforeReload: 'The page works at narrow widths.',
    storedDraft: null,
  })
})

it('keeps task comments after an unsuccessful resolution and reload', async () => {
  const sessionId = crypto.randomUUID()
  const seq = 43
  const storageKey = `agent-watch-web:card-draft:${JSON.stringify([
    'todo',
    sessionId,
    seq,
    'comment',
  ])}`
  const onResolve = vi.fn<Props['onResolve']>(() => Promise.resolve(false))
  const cardProps = props({ sessionId, seq, onResolve })
  renderCard(cardProps)
  setTextareaValue(
    requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
    ),
    'Retain the review note for another attempt.',
  )
  await act(async () => {
    requireElement(
      container.querySelector<HTMLButtonElement>('.chat-todo-footer button'),
    ).click()
    await Promise.resolve()
  })
  const storedDraftAfterFailure = window.localStorage.getItem(storageKey)
  act(() => {
    root?.unmount()
  })
  root = null
  renderCard(cardProps)

  const snapshot = () => ({
    resolveCalls: onResolve.mock.calls,
    restoredComment: requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
    ).value,
    storedDraftAfterFailure,
    storedDraftAfterReload: window.localStorage.getItem(storageKey),
  })

  expect(snapshot()).toEqual({
    resolveCalls: [
      ['completed', 'Retain the review note for another attempt.'],
    ],
    restoredComment: 'Retain the review note for another attempt.',
    storedDraftAfterFailure: 'Retain the review note for another attempt.',
    storedDraftAfterReload: 'Retain the review note for another attempt.',
  })
})

it('previews and sends an image pasted into the task comment', async () => {
  let resolveTodo: (succeeded: boolean) => void = () => undefined
  const todoResult = new Promise<boolean>((resolve) => {
    resolveTodo = resolve
  })
  let notifyTodoCalled: () => void = () => undefined
  const todoCalled = new Promise<void>((resolve) => {
    notifyTodoCalled = resolve
  })
  const onResolve = vi.fn<Props['onResolve']>(() => {
    notifyTodoCalled()
    return todoResult
  })
  const sessionId = crypto.randomUUID()
  renderCard(props({ sessionId, seq: 38, onResolve }))
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  await pasteImage(
    comment,
    new File(['image'], 'screen.png', { type: 'image/png' }),
  )

  const previewBeforeSend = container
    .querySelector<HTMLImageElement>('.attachment-preview-item img')
    ?.getAttribute('src')
  const resolveButton = requireElement(
    container.querySelector<HTMLButtonElement>('.chat-todo-footer button'),
  )
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 100))
  })
  expect(resolveButton.disabled).toBe(false)
  await act(async () => {
    resolveButton.click()
    await todoCalled
  })
  const canRemoveWhileSending =
    container.querySelector('[aria-label="Remove screen.png"]') !== null
  await act(async () => {
    resolveTodo(true)
    await todoResult
  })

  const snapshot = () => ({
    previewBeforeSend,
    canRemoveWhileSending,
    resolveCalls: onResolve.mock.calls,
    sentAttachments: onResolve.mock.calls[0]?.[2],
    completedPreview: container
      .querySelector<HTMLImageElement>('.attachment-preview-item img')
      ?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({
    previewBeforeSend: 'blob:todo-image',
    canRemoveWhileSending: false,
    resolveCalls: [
      [
        'completed',
        null,
        [
          {
            name: 'screen.png',
            mimeType: 'image/png',
            size: 5,
            data: 'aW1hZ2U=',
          },
        ],
      ],
    ],
    sentAttachments: [
      {
        name: 'screen.png',
        mimeType: 'image/png',
        size: 5,
        data: 'aW1hZ2U=',
      },
    ],
    completedPreview: 'blob:todo-image',
  })
})

it('attaches dropped images to the task comment without bubbling to the conversation', async () => {
  renderCard(props())
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  const conversationDrop = vi.fn()
  document.body.addEventListener('drop', conversationDrop)
  const drop = await dropImage(
    comment,
    new File(['image'], 'dropped.png', { type: 'image/png' }),
  )
  document.body.removeEventListener('drop', conversationDrop)

  const snapshot = () => ({
    dropPrevented: drop.defaultPrevented,
    conversationDropCalls: conversationDrop.mock.calls,
    attachmentNames: Array.from(
      container.querySelectorAll('.attachment-preview-item span'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    dropPrevented: true,
    conversationDropCalls: [],
    attachmentNames: ['dropped.png'],
  })
})

it('lets the conversation handle drops while the task is submitting', async () => {
  let resolveTodo: (succeeded: boolean) => void = () => undefined
  const todoResult = new Promise<boolean>((resolve) => {
    resolveTodo = resolve
  })
  let notifyTodoCalled: () => void = () => undefined
  const todoCalled = new Promise<void>((resolve) => {
    notifyTodoCalled = resolve
  })
  const onResolve = vi.fn<Props['onResolve']>(() => {
    notifyTodoCalled()
    return todoResult
  })
  renderCard(props({ onResolve }))
  const resolveButton = requireElement(
    container.querySelector<HTMLButtonElement>('.chat-todo-footer button'),
  )
  await act(async () => {
    resolveButton.click()
    await todoCalled
  })

  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
  )
  const dragEnter = dispatchFileDragEvent(comment, 'dragenter')
  const indicatorDuringSubmit =
    container.querySelector('.chat-card-comment-drop-zone .file-drop-indicator')
      ?.textContent ?? null
  const conversationDrops: string[] = []
  const onConversationDrop = () => conversationDrops.push('drop')
  document.body.addEventListener('drop', onConversationDrop)
  const drop = await dropImage(
    comment,
    new File(['image'], 'dropped.png', { type: 'image/png' }),
  )
  document.body.removeEventListener('drop', onConversationDrop)
  await act(async () => {
    resolveTodo(true)
    await todoResult
  })

  const snapshot = () => ({
    commentDisabled: comment.disabled,
    dragEnterPrevented: dragEnter.defaultPrevented,
    indicatorDuringSubmit,
    dropPrevented: drop.defaultPrevented,
    conversationDrops,
  })
  expect(snapshot()).toEqual({
    commentDisabled: true,
    dragEnterPrevented: false,
    indicatorDuringSubmit: null,
    dropPrevented: false,
    conversationDrops: ['drop'],
  })
})

it('shows a completed task compactly with its saved comment', () => {
  renderCard(
    props({
      resolution: 'completed',
      defaultComment: 'The task was completed in another tab.',
    }),
  )

  const snapshot = () => ({
    status: container.querySelector('h2')?.textContent,
    title: container.querySelector('h3')?.textContent,
    detail: container.querySelector('.chat-todo-detail')?.textContent,
    comment: container.querySelector('.chat-todo-completed-comment')
      ?.textContent,
    commentInput: container.querySelector('.chat-todo-comment') !== null,
    buttonCount: container.querySelectorAll('.chat-todo-footer button').length,
  })

  expect(snapshot()).toEqual({
    status: 'To-do · done',
    title: 'Check the updated layout on a phone',
    detail: undefined,
    comment: 'The task was completed in another tab.',
    commentInput: false,
    buttonCount: 0,
  })
})

it('shows the persisted comment when a pending task becomes completed', () => {
  renderCard(props())
  renderCard(
    props({
      resolution: 'completed',
      defaultComment: 'The task was completed in another tab.',
    }),
  )

  const snapshot = () => ({
    comment: container.querySelector('.chat-todo-completed-comment')
      ?.textContent,
    commentInput: container.querySelector('.chat-todo-comment') !== null,
    buttonCount: container.querySelectorAll('.chat-todo-footer button').length,
  })

  expect(snapshot()).toEqual({
    comment: 'The task was completed in another tab.',
    commentInput: false,
    buttonCount: 0,
  })
})

it('rejects a task with the trimmed optional comment', async () => {
  const onResolve = vi.fn(() => Promise.resolve(true))
  renderCard(props({ onResolve }))
  setTextareaValue(
    requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-todo-comment'),
    ),
    '  No longer needed.  ',
  )
  await act(async () => {
    const buttons = container.querySelectorAll<HTMLButtonElement>(
      '.chat-todo-footer button',
    )
    requireElement(buttons.item(1)).click()
    await Promise.resolve()
  })

  const snapshot = () => ({
    calls: onResolve.mock.calls,
    status: container.querySelector('h2')?.textContent,
    resolution: container
      .querySelector('.chat-todo-card')
      ?.getAttribute('data-resolution'),
    comment: container.querySelector('.chat-todo-completed-comment')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    calls: [['rejected', 'No longer needed.']],
    status: 'To-do · rejected',
    resolution: 'rejected',
    comment: 'No longer needed.',
  })
})

it('shows only the heading and title for a withdrawn task with a saved comment', () => {
  const title = 'Check the updated layout on a phone'
  renderCard(
    props({
      title,
      resolution: 'withdrawn',
      defaultComment: 'The plan changed.',
    }),
  )

  const snapshot = () => ({
    label: container.querySelector('article')?.getAttribute('aria-label'),
    headings: Array.from(
      container.querySelectorAll('h2, h3'),
      (heading) => heading.textContent,
    ),
    children: Array.from(
      container.querySelector('article')?.children ?? [],
      (child) => child.tagName,
    ),
    comment: container.querySelector('.chat-todo-completed-comment')
      ?.textContent,
    buttonCount: container.querySelectorAll('button').length,
  })
  expect(snapshot()).toEqual({
    label: 'User task, withdrawn',
    headings: ['To-do · withdrawn', title],
    children: ['H2', 'H3'],
    comment: undefined,
    buttonCount: 0,
  })
})

it('shows the session end time in a withdrawn to-do heading', () => {
  const title = 'Check the updated layout on a phone'
  renderCard(
    props({
      title,
      resolution: 'withdrawn',
      sessionEndedAt: new Date(2026, 10, 21, 14, 32).toISOString(),
      now: new Date(2026, 10, 21),
    }),
  )

  const snapshot = () => {
    const note = container.querySelector<HTMLElement>(
      '.chat-withdrawn-card-note',
    )
    return {
      label: container.querySelector('article')?.getAttribute('aria-label'),
      headings: Array.from(
        container.querySelectorAll('h2, h3'),
        (heading) => heading.textContent,
      ),
      lightText: note?.textContent,
      lightWeight: note === null ? null : getComputedStyle(note).fontWeight,
      buttonCount: container.querySelectorAll('button').length,
    }
  }

  expect(snapshot()).toEqual({
    label: 'User task, withdrawn',
    headings: ['To-do · withdrawn · session ended 14:32', title],
    lightText: ' · session ended 14:32',
    lightWeight: '400',
    buttonCount: 0,
  })
})

const pullRequestIssuesUrl =
  'https://github.com/sample-org/example-service/issues/2061'
const titleText =
  'retry() limit: sample-org/example-service#2061Move notification retries into retry() or tq-2048Pass the retry limit through the config, see the guide'
const titleLinks = [
  pullRequestIssuesUrl,
  'https://tq.fohte.net/tasks/2048',
  'https://example.test/guide',
]

it.each([
  {
    name: 'links the references of the title in a heading',
    resolution: null,
    folded: false,
    selector: 'h3',
    links: titleLinks,
    whiteSpace: 'normal',
  },
  {
    name: 'links the references of the title of a resolved to-do',
    resolution: 'completed' as const,
    folded: false,
    selector: 'h3',
    links: titleLinks,
    whiteSpace: 'normal',
  },
  {
    name: 'links the references of the title of a withdrawn to-do',
    resolution: 'withdrawn' as const,
    folded: false,
    selector: 'h3',
    links: titleLinks,
    whiteSpace: 'normal',
  },
  {
    name: 'puts no link inside the row button of a folded to-do',
    resolution: null,
    folded: true,
    selector: '.chat-todo-folded-title',
    links: [],
    whiteSpace: 'nowrap',
  },
])('$name', ({ resolution, folded, selector, links, whiteSpace }) => {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <TitleReferences>
        <TodoCard
          {...props({ title: titleWithReferences, resolution, folded })}
        />
      </TitleReferences>,
    )
  })

  const title = requireElement(container.querySelector<HTMLElement>(selector))
  const snapshot = () => ({
    text: title.textContent,
    code: Array.from(title.querySelectorAll('code'), (el) => el.textContent),
    states: Array.from(title.querySelectorAll('svg'), (el) =>
      el.getAttribute('aria-label'),
    ),
    links: Array.from(title.querySelectorAll('a'), (el) =>
      el.getAttribute('href'),
    ),
    whiteSpace: getComputedStyle(
      requireElement(title.querySelector('.markdown-title')),
    ).whiteSpace,
  })

  expect(snapshot()).toEqual({
    text: titleText,
    code: ['retry()'],
    states: ['Open', 'To do'],
    links,
    whiteSpace,
  })
})
