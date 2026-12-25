import '#index.css'

import { act, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { MessageComposer } from '#components/message-composer'
import { NewSessionPanel } from '#components/new-session-panel'
import { createNewSessionStoryState } from '#new-session-story-fixtures.test'

const imageSource = 'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs='
const ring = 'solid 2px rgb(161, 161, 170) offset 2px'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.className = 'agent-watch-shell'
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

function exampleAttachments(count: number) {
  return Array.from({ length: count }, (_, index) => ({
    id: `attachment-${String(index)}`,
    name: `image-${String(index)}.png`,
    size: 7,
    previewUrl: imageSource,
  }))
}

async function render(isMobile: boolean, content: ReactNode) {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(isMobile ? 390 : 1024, 844)
  root = createRoot(container)
  act(() => {
    root?.render(content)
  })
  return [
    ...container.querySelectorAll<HTMLButtonElement>(
      '.composer-attachment-image-trigger',
    ),
  ]
}

function renderComposer(isMobile: boolean, count: number) {
  return render(
    isMobile,
    <MessageComposer
      draft=""
      placeholder="Message session"
      disabled={false}
      isSending={false}
      isProcessingAttachments={false}
      isMobile={isMobile}
      canInterrupt={false}
      attachments={exampleAttachments(count)}
      onDraftChange={() => undefined}
      onKeyDown={() => undefined}
      onPasteFiles={() => undefined}
      onRemoveAttachment={() => undefined}
      onSend={() => undefined}
      onInterrupt={() => undefined}
    />,
  )
}

function renderPhoneNewSession(count: number) {
  return render(
    true,
    <NewSessionPanel
      place="pane"
      isMobile
      autoFocus={false}
      state={createNewSessionStoryState({
        selectedDirectory: { path: '/example/project', source: 'repo' },
        attachments: exampleAttachments(count).map((attachment) => ({
          ...attachment,
          file: new File([], attachment.name, { type: 'image/png' }),
        })),
      })}
      onClose={() => undefined}
      onStart={() => undefined}
    />,
  )
}

async function tabTo(element: HTMLElement) {
  for (let stop = 0; stop < 40; stop += 1) {
    await act(async () => userEvent.tab())
    if (document.activeElement === element) return
  }
}

function readOutline(element: HTMLElement) {
  const style = getComputedStyle(element)
  return style.outlineStyle === 'none'
    ? 'none'
    : `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor} offset ${style.outlineOffset}`
}

// Ancestors that cut off some of the 4px the ring takes on each side.
function findRingClippers(element: HTMLElement) {
  const target = element.getBoundingClientRect()
  const clippers: string[] = []
  for (
    let parent = element.parentElement;
    parent !== null;
    parent = parent.parentElement
  ) {
    const style = getComputedStyle(parent)
    if (style.overflowX === 'visible' && style.overflowY === 'visible') continue
    const rect = parent.getBoundingClientRect()
    if (
      target.top - 4 < rect.top ||
      target.left - 4 < rect.left ||
      target.bottom + 4 > rect.bottom ||
      target.right + 4 > rect.right
    ) {
      clippers.push(parent.className)
    }
  }
  return clippers
}

function readLayout() {
  return [
    ...container.querySelectorAll(
      '.composer-attachment-image-trigger, .composer-attachment-remove, textarea',
    ),
  ].map((element) => element.getBoundingClientRect().toJSON() as unknown)
}

it.each([
  { name: 'desktop', isMobile: false, count: 1 },
  { name: 'iPhone', isMobile: true, count: 1 },
  { name: 'iPhone with two rows', isMobile: true, count: 8 },
])(
  'shows the whole focus ring on the last image: $name',
  async ({ isMobile, count }) => {
    const last = (await renderComposer(isMobile, count)).at(-1)
    if (last === undefined) throw new Error('Expected an image trigger')

    await tabTo(last)

    const snapshot = () => ({
      focused: document.activeElement === last,
      outline: readOutline(last),
      clippedBy: findRingClippers(last),
    })
    expect(snapshot()).toEqual({
      focused: true,
      outline: ring,
      clippedBy: [],
    })
  },
)

it.each([
  {
    name: 'reply with two rows',
    renderImages: () => renderComposer(true, 8),
  },
  { name: 'New session', renderImages: () => renderPhoneNewSession(2) },
])(
  'keeps the iPhone layout while an image has focus: $name',
  async ({ renderImages }) => {
    const [first] = await renderImages()
    if (first === undefined) throw new Error('Expected an image trigger')
    const layout = readLayout()

    await tabTo(first)

    const snapshot = () => ({
      focused: document.activeElement === first,
      outline: readOutline(first),
      clippedBy: findRingClippers(first),
      layout: readLayout(),
    })
    expect(snapshot()).toEqual({
      focused: true,
      outline: ring,
      clippedBy: [],
      layout,
    })
  },
)

it('leaves the top edge of the iPhone textarea tappable at rest', async () => {
  await renderComposer(true, 8)
  const textarea = container.querySelector('textarea')
  if (textarea === null) throw new Error('Expected the textarea')

  const rect = textarea.getBoundingClientRect()
  expect(
    document.elementFromPoint(rect.left + rect.width / 2, rect.top + 1),
  ).toBe(textarea)
})

it.each([
  { name: 'desktop', isMobile: false, focused: true },
  // The phone composer cancels presses outside its text field to keep the
  // keyboard open, so the image never takes the focus.
  { name: 'iPhone', isMobile: true, focused: false },
])(
  'shows no focus ring after mouse use: $name',
  async ({ isMobile, focused }) => {
    const [trigger] = await renderComposer(isMobile, 1)
    if (trigger === undefined) throw new Error('Expected an image trigger')

    await act(async () => userEvent.click(trigger))
    await act(async () =>
      userEvent.click(
        page.getByRole('button', { name: 'Close image preview' }),
      ),
    )

    const snapshot = () => ({
      focused: document.activeElement === trigger,
      outline: readOutline(trigger),
    })
    expect(snapshot()).toEqual({ focused, outline: 'none' })
  },
)
