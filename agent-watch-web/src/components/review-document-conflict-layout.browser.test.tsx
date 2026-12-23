import '#index.css'

import { act, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { ReviewDocumentPanel } from '#components/review-document-panel'
import { ReviewDocumentPanelConflictStatus } from '#components/review-document-panel-conflict-status'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.style.display = 'flex'
  container.style.flexDirection = 'column'
  container.style.height = '400px'
  document.body.append(container)
  root = createRoot(container)
})

afterEach(async () => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  await page.viewport(414, 896)
  vi.unstubAllGlobals()
})

function render(node: ReactNode) {
  act(() => root?.render(node))
}

function element(selector: string): HTMLElement {
  const found = container.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`No element matches ${selector}`)
  return found
}

it.each([
  {
    name: 'desktop',
    width: 1280,
    height: '30px',
    fontSize: '12px',
    flexGrow: '0',
    flexBasis: 'auto',
  },
  {
    name: 'phone',
    width: 390,
    height: '44px',
    fontSize: '14px',
    flexGrow: '1',
    flexBasis: '100%',
  },
])(
  'draws the Compare button of the rewrite band on $name',
  async ({ width, height, fontSize, flexGrow, flexBasis }) => {
    await page.viewport(width, 800)
    render(
      <ReviewDocumentPanelConflictStatus
        status={{
          type: 'band',
          conflictUpdatedAt: null,
          onCompare: () => undefined,
        }}
      />,
    )

    const style = getComputedStyle(element('button'))
    const snapshot = () => ({
      height: style.height,
      padding: style.padding,
      border: `${style.borderTopWidth} ${style.borderTopStyle} ${style.borderTopColor}`,
      color: style.color,
      fontSize: style.fontSize,
      fontWeight: style.fontWeight,
      flexGrow: style.flexGrow,
      flexBasis: style.flexBasis,
    })
    expect(snapshot()).toEqual({
      height,
      padding: '0px 12px',
      border: '1px solid rgb(250, 250, 250)',
      color: 'rgb(10, 10, 10)',
      fontSize,
      fontWeight: '700',
      flexGrow,
      flexBasis,
    })
  },
)

it('keeps the comparison heading in place while the differences scroll', () => {
  const fields = Array.from(
    { length: 12 },
    (_, index) => `field_${String(index)}`,
  )
  const frontmatter = (value: string) =>
    Object.fromEntries(fields.map((field) => [field, value]))
  render(
    <ReviewDocumentPanel
      frontmatter={frontmatter('Mine')}
      body=""
      conflict="compare"
      baseDocument={{
        id: 'fixture-draft',
        revision: 'fixture-opened-revision',
        frontmatter: frontmatter('Opened'),
        body: '',
      }}
      latestDocument={{
        id: 'fixture-draft',
        revision: 'fixture-latest-revision',
        frontmatter: frontmatter('Latest'),
        body: '',
      }}
    />,
  )
  const heading = element('.review-document-conflict-heading')
  const differences = element('.review-document-conflict-scroll')
  const content = element('.review-document-content')
  const headingTop = heading.getBoundingClientRect().top

  differences.scrollTop = 100

  const snapshot = () => ({
    headingMovedBy: heading.getBoundingClientRect().top - headingTop,
    differencesScrolledBy: differences.scrollTop,
    contentOverflows: content.scrollHeight > content.clientHeight,
  })
  expect(snapshot()).toEqual({
    headingMovedBy: 0,
    differencesScrolledBy: 100,
    contentOverflows: false,
  })
})

it('tells a field the agent removed from one the latest never had', () => {
  render(
    <ReviewDocumentPanel
      frontmatter={{
        title: 'My title',
        reviewer: 'sample-reviewer',
        milestone: 'Sample milestone',
      }}
      body=""
      conflict="compare"
      baseDocument={{
        id: 'fixture-draft',
        revision: 'fixture-opened-revision',
        frontmatter: {
          title: 'Original title',
          reviewer: 'sample-reviewer',
        },
        body: '',
      }}
      latestDocument={{
        id: 'fixture-draft',
        revision: 'fixture-latest-revision',
        frontmatter: { title: 'Original title' },
        body: '',
      }}
    />,
  )

  const snapshot = () => ({
    description: element('.review-document-conflict-heading p').textContent,
    rows: Array.from(
      container.querySelectorAll('.review-document-conflict-row'),
      (row) => ({
        field: row.querySelector('header strong')?.textContent,
        values: Array.from(
          row.querySelectorAll('.review-document-conflict-value-content'),
          (value) => value.textContent,
        ),
      }),
    ),
  })
  expect(snapshot()).toEqual({
    description:
      'Yours is what you have here. Latest is the file the agent saved at an unknown time.',
    rows: [
      { field: 'title', values: ['My title', 'Original title'] },
      {
        field: 'reviewer',
        values: ['sample-reviewer', '(removed in the latest)'],
      },
      {
        field: 'milestone',
        values: ['Sample milestone', '(not in the latest)'],
      },
    ],
  })
})
