import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { SessionStatusPanel } from '#components/session-status-panel'
import { useConversationStatusPanel } from '#components/use-conversation-status-panel'
import type { Session } from '#types'

const session: Session = {
  id: 'fixture-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Fixture session',
  preview: null,
  elapsedSeconds: 20,
  unread: false,
  task: null,
  repo: 'example/project',
  project: 'Example project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  reviewDocumentId: 'fixture-draft',
}

const summary: ReviewDocumentSummary = {
  id: 'fixture-draft',
  kind: 'pr_draft',
  target: { repository: 'example/project', branch: 'feature/sample' },
  isEditor: true,
  canSave: true,
  canFinish: true,
}

const baseDocument = {
  id: 'fixture-draft',
  revision: 'fixture-revision-a',
  frontmatter: { title: 'Original title', unchanged: 'Original value' },
  body: 'Original draft body.',
}

const latestDocument = {
  id: 'fixture-draft',
  revision: 'fixture-revision-b',
  frontmatter: { title: 'Agent title', unchanged: 'Agent value' },
  body: 'Latest draft body.',
}

let container: HTMLDivElement
let root: Root | null = null

function ConflictHarness() {
  const [statusPanelOpen, setStatusPanelOpen] = useState(true)
  const panel = useConversationStatusPanel({
    session,
    reviewDocumentSummaries: { status: 'ready', summaries: [summary] },
    backgroundTasks: [],
    statusPanelOpen,
    onOpenStatusPanel: () => {
      setStatusPanelOpen(true)
    },
    onAction: () => Promise.resolve(true),
    onCloseStatusPanel: () => undefined,
  })
  return statusPanelOpen ? (
    <SessionStatusPanel
      tabs={panel.tabs}
      activeTabId={panel.activeTabId}
      onTabChange={panel.onTabChange}
      onClose={() => {
        setStatusPanelOpen(false)
      }}
      showCollapseControl={false}
      size="desktop"
    />
  ) : null
}

function renderPanel(withFeedback = false) {
  act(() => {
    root?.render(
      withFeedback ? (
        <AsyncActionFeedbackProvider>
          <ConflictHarness />
        </AsyncActionFeedbackProvider>
      ) : (
        <ConflictHarness />
      ),
    )
  })
}

function requestUrl(input: RequestInfo | URL): string {
  return typeof input === 'string'
    ? input
    : input instanceof URL
      ? input.href
      : input.url
}

async function waitForState(condition: () => boolean) {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    if (condition()) return
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 10))
    })
  }
  if (condition()) return
  throw new Error('The expected draft conflict state did not appear')
}

async function editDraft(title: string, body: string) {
  await act(async () => {
    await page.getByRole('textbox', { name: 'Draft title' }).fill(title)
    await page.getByRole('button', { name: 'Edit', exact: true }).click()
    await page.getByRole('textbox', { name: 'Markdown body' }).fill(body)
    await page.getByRole('button', { name: 'Preview', exact: true }).click()
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.style.display = 'flex'
  container.style.width = '640px'
  container.style.height = '800px'
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('keeps unsaved edits and shows the rewrite band after an external refresh', async () => {
  let documentRequests = 0
  let externalRewrite = false
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => {
      documentRequests += 1
      return Promise.resolve(
        Response.json(externalRewrite ? latestDocument : baseDocument, {
          status: 200,
        }),
      )
    }),
  )
  renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
        ?.value === 'Original title',
  )
  await editDraft('My title', 'My draft body.')
  externalRewrite = true
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests >= 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )

  const snapshot = () => ({
    title: container.querySelector<HTMLInputElement>(
      '[aria-label="Draft title"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
    banner: normalizeBannerText(
      container.querySelector('.review-document-conflict-band')?.textContent ??
        '',
    ),
  })
  expect(snapshot()).toEqual({
    title: 'My title',
    body: 'My draft body.',
    banner: 'Updated by the agent at <time> · your edits are keptCompare',
  })
})

it('keeps edited fields on the latest revision and saves them when Keep my version is chosen', async () => {
  let documentRequests = 0
  const requests: Array<{ url: string; body: unknown }> = []
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input, init) => {
      const url = requestUrl(input)
      const body =
        typeof init?.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : null
      requests.push({ url, body })
      if (url.endsWith('/review-document/save')) {
        return Promise.resolve(
          Response.json({ success: true, revision: 'fixture-revision-c' }),
        )
      }
      documentRequests += 1
      return Promise.resolve(
        Response.json(documentRequests === 1 ? baseDocument : latestDocument),
      )
    }),
  )
  renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
        ?.value === 'Original title',
  )
  await editDraft('My title', 'My draft body.')
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests >= 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Compare' }).click()
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Keep my version' }).click()
  })
  await waitForState(
    () =>
      container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-status') === 'saved',
  )

  expect(requests).toEqual([
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-draft',
      body: null,
    },
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-draft',
      body: null,
    },
    {
      url: '/api/sessions/fixture-session/review-document/save',
      body: {
        id: 'fixture-draft',
        revision: 'fixture-revision-b',
        frontmatter: { title: 'My title', unchanged: 'Agent value' },
        body: 'My draft body.',
      },
    },
  ])
})

it('combines nested user and agent frontmatter edits when Keep my version is chosen', async () => {
  let documentRequests = 0
  const requests: Array<{ url: string; body: unknown }> = []
  const nestedBaseDocument = {
    ...baseDocument,
    frontmatter: {
      title: 'Original title',
      plan: {
        summary: 'Original summary',
        target: 'Original target',
        retired: 'Remove when unchanged',
        userRemoved: 'Original value',
      },
    },
  }
  const nestedLatestDocument = {
    ...latestDocument,
    frontmatter: {
      title: 'Agent title',
      plan: { summary: 'Original summary', target: 'Agent target' },
    },
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input, init) => {
      const url = requestUrl(input)
      const body =
        typeof init?.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : null
      requests.push({ url, body })
      if (url.endsWith('/review-document/save')) {
        return Promise.resolve(
          Response.json({ success: true, revision: 'fixture-revision-c' }),
        )
      }
      documentRequests += 1
      return Promise.resolve(
        Response.json(
          documentRequests === 1 ? nestedBaseDocument : nestedLatestDocument,
        ),
      )
    }),
  )
  renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="summary"]')
        ?.value === 'Original summary',
  )
  await act(async () => {
    await page.getByRole('textbox', { name: 'summary' }).fill('My summary')
    await page.getByRole('textbox', { name: 'userRemoved' }).fill('My value')
  })
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests >= 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Compare' }).click()
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Keep my version' }).click()
  })
  await waitForState(
    () =>
      container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-status') === 'saved',
  )

  expect(requests).toEqual([
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-draft',
      body: null,
    },
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-draft',
      body: null,
    },
    {
      url: '/api/sessions/fixture-session/review-document/save',
      body: {
        id: 'fixture-draft',
        revision: 'fixture-revision-b',
        frontmatter: {
          title: 'Agent title',
          plan: {
            summary: 'My summary',
            target: 'Agent target',
            userRemoved: 'My value',
          },
        },
        body: 'Latest draft body.',
      },
    },
  ])
})

it('keeps only edited descendants when the latest draft removes their parent object', async () => {
  let documentRequests = 0
  const requests: Array<{ url: string; body: unknown }> = []
  const nestedBaseDocument = {
    ...baseDocument,
    frontmatter: {
      title: 'Original title',
      plan: { summary: 'Original summary', target: 'Original target' },
    },
  }
  const nestedLatestDocument = {
    ...latestDocument,
    frontmatter: { title: 'Agent title' },
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input, init) => {
      const url = requestUrl(input)
      const body =
        typeof init?.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : null
      requests.push({ url, body })
      if (url.endsWith('/review-document/save')) {
        return Promise.resolve(
          Response.json({ success: true, revision: 'fixture-revision-c' }),
        )
      }
      documentRequests += 1
      return Promise.resolve(
        Response.json(
          documentRequests === 1 ? nestedBaseDocument : nestedLatestDocument,
        ),
      )
    }),
  )
  renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="summary"]')
        ?.value === 'Original summary',
  )
  await act(async () => {
    await page.getByRole('textbox', { name: 'summary' }).fill('My summary')
  })
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests >= 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Compare' }).click()
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Keep my version' }).click()
  })
  await waitForState(
    () =>
      container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-status') === 'saved',
  )

  expect(requests).toEqual([
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-draft',
      body: null,
    },
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-draft',
      body: null,
    },
    {
      url: '/api/sessions/fixture-session/review-document/save',
      body: {
        id: 'fixture-draft',
        revision: 'fixture-revision-b',
        frontmatter: {
          title: 'Agent title',
          plan: { summary: 'My summary' },
        },
        body: 'Latest draft body.',
      },
    },
  ])
})

it('loads the latest draft and keeps the prior edits available after Use latest and re-edit', async () => {
  let documentRequests = 0
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => {
      documentRequests += 1
      return Promise.resolve(
        Response.json(documentRequests === 1 ? baseDocument : latestDocument),
      )
    }),
  )
  renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
        ?.value === 'Original title',
  )
  await editDraft('My title', 'My draft body.')
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests >= 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Compare' }).click()
    await page.getByRole('button', { name: 'Use latest and re-edit' }).click()
  })

  const snapshot = () => ({
    title: container.querySelector<HTMLInputElement>(
      '[aria-label="Draft title"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
    previousEdits: Array.from(
      container.querySelectorAll('.review-document-previous-edits li'),
      (edit) => ({
        text: edit.textContent,
        copy: edit.querySelector('button')?.textContent,
      }),
    ),
  })
  expect(snapshot()).toEqual({
    title: 'Agent title',
    body: 'Latest draft body.',
    previousEdits: [
      { text: 'frontmatter.titleMy titleCopy', copy: 'Copy' },
      { text: 'bodyMy draft body.Copy', copy: 'Copy' },
    ],
  })
})

it('keeps edits from each re-edit available after another rewrite', async () => {
  let documentRequests = 0
  const secondLatestDocument = {
    ...latestDocument,
    revision: 'fixture-revision-c',
    frontmatter: { title: 'Another agent title', unchanged: 'Another value' },
    body: 'Another latest draft body.',
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => {
      documentRequests += 1
      const document =
        documentRequests === 1
          ? baseDocument
          : documentRequests === 2
            ? latestDocument
            : secondLatestDocument
      return Promise.resolve(Response.json(document))
    }),
  )
  renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
        ?.value === 'Original title',
  )
  await editDraft('My title', 'My draft body.')
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests >= 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Compare' }).click()
    await page.getByRole('button', { name: 'Use latest and re-edit' }).click()
  })
  await editDraft('Second title', 'Second draft body.')
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests >= 3)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Compare' }).click()
    await page.getByRole('button', { name: 'Use latest and re-edit' }).click()
  })

  const snapshot = () => ({
    title: container.querySelector<HTMLInputElement>(
      '[aria-label="Draft title"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
    previousEdits: Array.from(
      container.querySelectorAll('.review-document-previous-edits li'),
      (edit) => edit.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    title: 'Another agent title',
    body: 'Another latest draft body.',
    previousEdits: [
      'frontmatter.titleMy titleCopy',
      'bodyMy draft body.Copy',
      'frontmatter.titleSecond titleCopy',
      'bodySecond draft body.Copy',
    ],
  })
})

it('shows a PR conflict toast whose Compare button opens the draft comparison', async () => {
  let documentRequests = 0
  let actionRequested = false
  const conflictBaseDocument = {
    ...baseDocument,
    body: 'Opening line.\nOriginal middle line.\nClosing line.',
  }
  const conflictLatestDocument = {
    ...latestDocument,
    body: 'Opening line.\nLatest middle line.\nClosing line.',
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((_input, init) => {
      const method = init?.method ?? 'GET'
      if (method === 'POST') {
        actionRequested = true
        return Promise.resolve(
          Response.json(
            {
              code: 'review_document_changed',
              error: 'The draft changed after it was opened.',
            },
            { status: 409 },
          ),
        )
      }
      documentRequests += 1
      return Promise.resolve(
        Response.json(
          documentRequests === 1
            ? conflictBaseDocument
            : conflictLatestDocument,
        ),
      )
    }),
  )
  renderPanel(true)
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
        ?.value === 'Original title',
  )
  await editDraft('My title', 'Opening line.\nMy middle line.\nClosing line.')
  await act(async () => {
    await page.getByRole('button', { name: 'Create PR' }).click()
  })
  await waitForState(
    () =>
      actionRequested &&
      container.querySelector('.async-action-item--toast strong')
        ?.textContent === 'Did not create PR · draft was rewritten',
  )
  await waitForState(() => documentRequests === 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page
      .getByRole('button', { name: 'Close session status panel' })
      .click()
  })
  await waitForState(
    () => container.querySelector('.session-status-panel') === null,
  )
  const compareButton = container.querySelector<HTMLButtonElement>(
    '.async-action-item--toast button',
  )
  if (compareButton !== null) {
    act(() => {
      compareButton.click()
    })
  }

  const snapshot = () => ({
    toast: container.querySelector('.async-action-item--toast strong')
      ?.textContent,
    panelOpen: container.querySelector('.session-status-panel') !== null,
    activeTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    comparison: {
      title: container.querySelector('.review-document-conflict h2')
        ?.textContent,
      rows: Array.from(
        container.querySelectorAll('.review-document-conflict-row'),
        (row) => ({
          field: row.querySelector('strong')?.textContent,
          values: Array.from(
            row.querySelectorAll('.review-document-conflict-value'),
            (value) => ({
              kept: value.getAttribute('data-kept'),
              dimmed: value.classList.contains(
                'review-document-conflict-value--not-kept',
              ),
              lines: Array.from(
                value.querySelectorAll('[data-diff-kind]'),
                (line) => ({
                  kind: line.getAttribute('data-diff-kind'),
                  text: line.querySelector(
                    '.review-document-conflict-line-content',
                  )?.textContent,
                }),
              ),
            }),
          ),
          sources: Array.from(
            row.querySelectorAll('.review-document-conflict-value'),
            (value) =>
              value
                .querySelector('.review-document-conflict-dot')
                ?.getAttribute('aria-label') ?? null,
          ),
        }),
      ),
    },
  })
  expect(snapshot()).toEqual({
    toast: 'Did not create PR · draft was rewritten',
    panelOpen: true,
    activeTab: 'Review1',
    comparison: {
      title: 'Compare with the latest',
      rows: [
        {
          field: 'frontmatter.title',
          values: [
            {
              kept: 'true',
              dimmed: false,
              lines: [
                { kind: 'removed', text: 'Original title' },
                { kind: 'added', text: 'My title' },
              ],
            },
            {
              kept: 'false',
              dimmed: true,
              lines: [
                { kind: 'removed', text: 'Original title' },
                { kind: 'added', text: 'Agent title' },
              ],
            },
          ],
          sources: ['Changed by you', 'Changed by the agent'],
        },
        {
          field: 'frontmatter.unchanged',
          values: [
            {
              kept: 'false',
              dimmed: true,
              lines: [{ kind: 'context', text: 'Original value' }],
            },
            {
              kept: 'true',
              dimmed: false,
              lines: [
                { kind: 'removed', text: 'Original value' },
                { kind: 'added', text: 'Agent value' },
              ],
            },
          ],
          sources: [null, 'Changed by the agent'],
        },
        {
          field: 'body',
          values: [
            {
              kept: 'true',
              dimmed: false,
              lines: [
                { kind: 'context', text: 'Opening line.' },
                { kind: 'removed', text: 'Original middle line.' },
                { kind: 'added', text: 'My middle line.' },
                { kind: 'context', text: 'Closing line.' },
              ],
            },
            {
              kept: 'false',
              dimmed: true,
              lines: [
                { kind: 'context', text: 'Opening line.' },
                { kind: 'removed', text: 'Original middle line.' },
                { kind: 'added', text: 'Latest middle line.' },
                { kind: 'context', text: 'Closing line.' },
              ],
            },
          ],
          sources: ['Changed by you', 'Changed by the agent'],
        },
      ],
    },
  })
})

it('shows the latest draft refresh failure after Create PR reports a conflict', async () => {
  let documentRequests = 0
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((_input, init) => {
      if (init?.method === 'POST') {
        return Promise.resolve(
          Response.json(
            {
              code: 'review_document_changed',
              error: 'The draft changed after it was opened.',
            },
            { status: 409 },
          ),
        )
      }
      documentRequests += 1
      return Promise.resolve(
        documentRequests === 1
          ? Response.json(baseDocument)
          : Response.json(
              { error: 'The latest draft request failed.' },
              { status: 503 },
            ),
      )
    }),
  )
  renderPanel(true)
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>('[aria-label="Draft title"]')
        ?.value === 'Original title',
  )
  await editDraft('My title', 'My draft body.')
  await act(async () => {
    await page.getByRole('button', { name: 'Create PR' }).click()
  })
  await waitForState(() => documentRequests === 2)
  await waitForState(
    () =>
      container.querySelector('.review-document-refresh-error')?.textContent ===
      'Could not check for a newer draft: The latest draft request failed.',
  )
  const conflictBandText = normalizeBannerText(
    container.querySelector('.review-document-conflict-band')?.textContent ??
      '',
  )
  const bandCompareButton = container.querySelector<HTMLButtonElement>(
    '.review-document-conflict-band button',
  )
  if (bandCompareButton === null) {
    throw new Error('Expected the conflict band Compare button')
  }
  act(() => {
    bandCompareButton.click()
  })

  const snapshot = () => ({
    band: conflictBandText,
    comparison: {
      title: container.querySelector('.review-document-conflict h2')
        ?.textContent,
      subtitle: container.querySelector('.review-document-conflict-heading p')
        ?.textContent,
      status: container.querySelector(
        '.review-document-conflict [role="status"]',
      )?.textContent,
      actions: Array.from(
        container.querySelectorAll('.review-document-conflict button'),
        (button) => button.textContent,
      ),
      rows: container.querySelectorAll('.review-document-conflict-row').length,
    },
  })
  expect(snapshot()).toEqual({
    band: 'Updated by the agent at <time> · your edits are keptCompare',
    comparison: {
      title: 'Compare with the latest',
      subtitle: 'The latest draft is unavailable.',
      status:
        "Could not load the agent's latest draft: The latest draft request failed.",
      actions: ['Back to editing', 'Retry latest draft'],
      rows: 0,
    },
  })
})

function normalizeBannerText(value: string) {
  return value.replace(/ at [^·]+ ·/u, ' at <time> ·')
}
