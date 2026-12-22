import '#index.css'

import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { FileOverlay } from '#components/file-overlay'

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
