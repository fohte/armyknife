import '#index.css'

import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { FileOverlay } from '#components/file-overlay'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'

let container: HTMLDivElement
let root: Root
const onClose = vi.fn()

beforeEach(() => {
  onClose.mockClear()
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  root.unmount()
  container.remove()
})

const numberedLines = (count: number) =>
  Array.from({ length: count }, (_, index) => `line ${String(index + 1)}`).join(
    '\n',
  )

const overlay = () => document.querySelector<HTMLDialogElement>('.file-overlay')

const texts = (selector: string) =>
  [...document.querySelectorAll(selector)].map((element) => element.textContent)

function shownAroundTheLines() {
  const body = document.querySelector('.file-view-body')
  const visible = body?.getBoundingClientRect()
  const lines = body
    ?.querySelector('[data-file-target]')
    ?.getBoundingClientRect()
  return {
    linesInSight:
      visible !== undefined &&
      lines !== undefined &&
      lines.top >= visible.top &&
      lines.bottom <= visible.bottom,
    jump: texts('.file-view-jump'),
  }
}

it('opens at the referenced lines and goes back to them', async () => {
  root.render(
    <FileOverlay
      reference={{
        text: 'notes/retry.txt:120',
        path: 'notes/retry.txt',
        lines: { start: 120, end: 120 },
      }}
      content={{ status: 'found', value: numberedLines(200) }}
      onClose={onClose}
    />,
  )
  const atTheLines = { linesInSight: true, jump: [] }
  await expect.poll(shownAroundTheLines).toEqual(atTheLines)

  document.querySelector('.file-view-body')?.scrollTo(0, 100_000)
  await expect.poll(shownAroundTheLines).toEqual({
    linesInSight: false,
    jump: ['Back to line 120↑'],
  })

  await userEvent.click(page.getByRole('button', { name: 'Back to line 120' }))
  await expect.poll(shownAroundTheLines).toEqual(atTheLines)
})

it('previews Markdown without command buttons and shows its source', async () => {
  root.render(
    <MarkdownCommandContextProvider
      sessionId="session-a"
      sessionTitle="Retry the notifications"
    >
      <FileOverlay
        reference={{
          text: 'docs/guide.md',
          path: 'docs/guide.md',
          lines: null,
        }}
        content={{
          status: 'found',
          value: '# Guide\n\nRun `! printf safe` first.\n',
        }}
        onClose={onClose}
      />
    </MarkdownCommandContextProvider>,
  )
  const shown = () => ({
    headings: texts('.file-view h1'),
    buttons: [...document.querySelectorAll('.file-overlay button')].map(
      (button) => button.getAttribute('aria-label') ?? button.textContent,
    ),
    lineNumbers: texts('.file-view-number'),
  })
  const preview = {
    headings: ['Guide'],
    buttons: ['Preview', 'Source', 'Close'],
    lineNumbers: [],
  }
  await expect.poll(shown).toEqual(preview)

  await userEvent.click(page.getByRole('button', { name: 'Source' }))
  await expect.poll(shown).toEqual({
    ...preview,
    headings: [],
    lineNumbers: ['1', '2', '3'],
  })
})

// The whole of a file that mentions a session.
function fileWithSessionLink(isMobile: boolean) {
  const id = '0f9a3c1e-5b7d-4e2a-9c4f-1d6b8a2e7f30'
  return (
    <MarkdownSessionLinksProvider
      isMobile={isMobile}
      sessions={[{ id, repo: 'example/sample', task: null }]}
    >
      <FileOverlay
        mobile={isMobile}
        reference={{
          text: 'docs/guide.md',
          path: 'docs/guide.md',
          lines: null,
        }}
        content={{ status: 'found', value: `Ask ${id}.\n` }}
        onClose={onClose}
      />
    </MarkdownSessionLinksProvider>
  )
}

// A card under the file is not what is hit at its center.
function shownCard(selector: string) {
  const card = document.querySelector(selector)
  if (card === null) return 'closed'
  const { x, y, width, height } = card.getBoundingClientRect()
  const hit = document.elementFromPoint(x + width / 2, y + height / 2)
  return card.contains(hit) ? 'on top' : 'covered'
}

it('raises the sheet of a link over the file and closes it first on Esc', async () => {
  root.render(fileWithSessionLink(true))
  const sheetAndCloses = () => ({
    sheet: shownCard('.reference-sheet'),
    closes: onClose.mock.calls.length,
  })

  await userEvent.click(page.getByRole('link'))
  await expect.poll(sheetAndCloses).toEqual({ sheet: 'on top', closes: 0 })

  await userEvent.keyboard('{Escape}')
  await expect.poll(sheetAndCloses).toEqual({ sheet: 'closed', closes: 0 })

  await userEvent.keyboard('{Escape}')
  await expect.poll(sheetAndCloses).toEqual({ sheet: 'closed', closes: 1 })
})

it('raises the hover card of a link over the file', async () => {
  root.render(fileWithSessionLink(false))

  await userEvent.hover(page.getByRole('link'))

  await expect.poll(() => shownCard('.reference-popover')).toBe('on top')
})

it('closes on a press outside, not on a selection that ends outside', async () => {
  root.render(
    <FileOverlay
      reference={{
        text: 'notes/retry.txt',
        path: 'notes/retry.txt',
        lines: null,
      }}
      content={{ status: 'found', value: numberedLines(3) }}
      onClose={onClose}
    />,
  )
  await expect.poll(() => overlay()?.open).toBe(true)

  // Dragging from the file to outside of it ends with a click on the dialog.
  document
    .querySelector('.file-view-row')
    ?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
  overlay()?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  expect(overlay()?.open).toBe(true)

  await userEvent.click(page.getByRole('dialog', { name: 'File' }), {
    position: { x: 5, y: 5 },
  })
  await expect.poll(() => onClose.mock.calls.length).toBe(1)
})
