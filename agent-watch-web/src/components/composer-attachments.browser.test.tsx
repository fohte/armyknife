import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { MessageComposer } from '#components/message-composer'

const imageSource = 'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs='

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

async function renderComposer(isMobile: boolean, count: number) {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(isMobile ? 390 : 1024, 844)
  root = createRoot(container)
  act(() => {
    root?.render(
      <MessageComposer
        draft=""
        placeholder="Message session"
        disabled={false}
        isSending={false}
        isProcessingAttachments={false}
        isMobile={isMobile}
        canInterrupt={false}
        attachments={Array.from({ length: count }, (_, index) => ({
          id: `attachment-${String(index)}`,
          name: `image-${String(index)}.png`,
          size: 7,
          previewUrl: imageSource,
        }))}
        onDraftChange={() => undefined}
        onKeyDown={() => undefined}
        onPasteFiles={() => undefined}
        onRemoveAttachment={() => undefined}
        onSend={() => undefined}
        onInterrupt={() => undefined}
      />,
    )
  })
  return [
    ...container.querySelectorAll<HTMLButtonElement>(
      '.composer-attachment-image-trigger',
    ),
  ]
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

it.each([
  { name: 'desktop', isMobile: false, count: 1 },
  { name: 'iPhone', isMobile: true, count: 1 },
  { name: 'iPhone with two rows', isMobile: true, count: 8 },
])(
  'shows the whole focus ring on the last image: $name',
  async ({ isMobile, count }) => {
    const triggers = await renderComposer(isMobile, count)
    const last = triggers.at(-1)
    if (last === undefined) throw new Error('Expected an image trigger')

    // Each attachment takes two tab stops: the image and its remove button.
    for (let stop = 0; stop < count * 2 - 1; stop += 1) {
      await act(async () => userEvent.tab())
    }

    const snapshot = () => ({
      focused: document.activeElement === last,
      outline: readOutline(last),
      clippedBy: findRingClippers(last),
    })
    expect(snapshot()).toEqual({
      focused: true,
      outline: 'solid 2px rgb(161, 161, 170) offset 2px',
      clippedBy: [],
    })
  },
)

it.each([
  { name: 'desktop', isMobile: false },
  { name: 'iPhone', isMobile: true },
])('shows no focus ring after mouse use: $name', async ({ isMobile }) => {
  const [trigger] = await renderComposer(isMobile, 1)
  if (trigger === undefined) throw new Error('Expected an image trigger')

  await act(async () => userEvent.click(trigger))
  await act(async () =>
    userEvent.click(page.getByRole('button', { name: 'Close image preview' })),
  )

  const snapshot = () => ({
    focused: document.activeElement === trigger,
    outline: readOutline(trigger),
  })
  expect(snapshot()).toEqual({ focused: true, outline: 'none' })
})
