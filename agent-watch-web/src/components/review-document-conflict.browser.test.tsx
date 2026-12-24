import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import { replaceDraftBody } from '#components/replace-draft-body.test'
import { ReviewDocumentStoreProvider } from '#components/review-document-store'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { SessionViewTabs } from '#components/session-view-tabs'
import { useConversationPanels } from '#components/use-conversation-panels'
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
  reviewDocumentIds: ['fixture-draft'],
}

const summary: ReviewDocumentSummary = {
  id: 'fixture-draft',
  kind: 'pr_draft',
  target: { repository: 'example/project', branch: 'feature/sample' },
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
let restoreClipboard: (() => void) | null = null

function ConflictHarness({
  sessionId = session.id,
  isMobile = false,
  sessionInfoOpen = false,
  onCloseSessionInfo = () => undefined,
}: {
  sessionId?: string
  isMobile?: boolean
  sessionInfoOpen?: boolean
  onCloseSessionInfo?: () => void
}) {
  const panel = useConversationPanels({
    session: { ...session, id: sessionId },
    reviewDocumentSummaries: { status: 'ready', summaries: [summary] },
    backgroundTasks: [],
    isMobile,
    sessionInfoOpen,
    onCloseSessionInfo,
    onAction: () => Promise.resolve(true),
  })
  return (
    <>
      <SessionViewTabs
        tabs={panel.sessionTabs}
        activeTabId={panel.selectedSessionTabId}
        onSelect={panel.selectSessionTab}
      />
      {panel.sessionTabPanels.map(({ id, content }) =>
        panel.visitedSessionTabIds.has(id) ? (
          <div key={id} hidden={panel.selectedSessionTabId !== id}>
            {content}
          </div>
        ) : null,
      )}
    </>
  )
}

async function renderPanel(
  withFeedback = false,
  isMobile = false,
  sessionInfoOpen = false,
  onCloseSessionInfo: () => void = () => undefined,
) {
  act(() => {
    root?.render(
      withFeedback ? (
        <AsyncActionFeedbackProvider>
          <ConflictHarness
            isMobile={isMobile}
            sessionInfoOpen={sessionInfoOpen}
            onCloseSessionInfo={onCloseSessionInfo}
          />
        </AsyncActionFeedbackProvider>
      ) : (
        <ConflictHarness
          isMobile={isMobile}
          sessionInfoOpen={sessionInfoOpen}
          onCloseSessionInfo={onCloseSessionInfo}
        />
      ),
    )
  })
  await act(async () => {
    await page.getByRole('tab', { name: 'PR draft' }).click()
  })
}

// Shows one session's pane at a time as the app does. `null` stands for a screen
// without a pane, such as an Inbox item or the Board.
async function showSession(sessionId: string | null) {
  act(() => {
    root?.render(
      <ReviewDocumentStoreProvider>
        {sessionId === null ? null : (
          <ConflictHarness key={sessionId} sessionId={sessionId} />
        )}
      </ReviewDocumentStoreProvider>,
    )
  })
  if (sessionId === null) return
  await act(async () => {
    await page.getByRole('tab', { name: 'PR draft' }).click()
  })
}

function draftSnapshot() {
  return {
    title: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
  }
}

function deferredResponse() {
  let resolve: (response: Response) => void = () => undefined
  const promise = new Promise<Response>((done) => {
    resolve = done
  })
  return { promise, resolve }
}

async function respond(
  deferred: ReturnType<typeof deferredResponse>,
  response: Response,
) {
  await act(async () => {
    deferred.resolve(response)
    await new Promise((resolve) => window.setTimeout(resolve, 10))
  })
}

async function waitForTitle(title: string) {
  await waitForState(() => draftSnapshot().title === title)
}

async function clickButton(name: string) {
  await act(async () => {
    await page.getByRole('button', { name, exact: true }).click()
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
  for (let attempt = 0; attempt < 300; attempt += 1) {
    if (condition()) return
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 10))
    })
  }
  if (condition()) return
  throw new Error('The expected draft conflict state did not appear')
}

async function editDraft(title: string, body: string, previewText = body) {
  await act(async () => {
    await page.getByRole('textbox', { name: 'Draft title' }).fill(title)
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Edit', exact: true }).click()
  })
  act(() => {
    replaceDraftBody(container, body)
  })
  await waitForState(
    () =>
      Array.from(
        container.querySelectorAll('.review-document-editor .cm-line'),
        (line) => line.textContent,
      ).join('\n') === body,
  )
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent.trim() ===
      previewText,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Preview', exact: true }).click()
  })
  await waitForState(() => {
    return (
      container
        .querySelector<HTMLButtonElement>(
          '.review-document-view-toggle button[aria-pressed="true"]',
        )
        ?.textContent.trim() === 'Preview'
    )
  })
}

it('keeps draft edits after switching to Conversation and back', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => Promise.resolve(Response.json(baseDocument))),
  )
  await renderPanel()
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
  )
  await editDraft('My title', 'My draft body.')
  await act(async () => {
    await page.getByRole('tab', { name: 'Conversation' }).click()
  })
  await act(async () => {
    await page.getByRole('tab', { name: 'PR draft' }).click()
  })

  const snapshot = () => ({
    title: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
  })
  expect(snapshot()).toEqual({
    title: 'My title',
    body: 'My draft body.',
  })
})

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
  restoreClipboard?.()
  restoreClipboard = null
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
  await renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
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
    title: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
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
  await renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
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
  await renderPanel()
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
  await renderPanel()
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
  const writeText = vi.fn<(text: string) => Promise<void>>(() =>
    Promise.resolve(),
  )
  const originalClipboard = Object.getOwnPropertyDescriptor(
    navigator,
    'clipboard',
  )
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  restoreClipboard = () => {
    if (originalClipboard === undefined) {
      Reflect.deleteProperty(navigator, 'clipboard')
    } else {
      Object.defineProperty(navigator, 'clipboard', originalClipboard)
    }
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => {
      documentRequests += 1
      return Promise.resolve(
        Response.json(documentRequests === 1 ? baseDocument : latestDocument),
      )
    }),
  )
  await renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
  )
  await editDraft('My title', '- My draft body.', 'My draft body.')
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
  await page.getByRole('button', { name: 'Copy Body edit 2' }).click()
  await waitForState(
    () =>
      container.querySelector('.sr-only[role="status"]')?.textContent ===
      'Body copied',
  )

  const snapshot = () => ({
    title: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
    previousEdits: Array.from(
      container.querySelectorAll('.review-document-previous-edits li'),
      (edit) => ({
        text: edit.textContent,
        lines: Array.from(edit.querySelectorAll('pre > *'), (line) => ({
          text: line.textContent,
          className: line.className,
        })),
        copy: edit.querySelector('button')?.textContent,
      }),
    ),
    clipboardCalls: writeText.mock.calls,
  })
  expect(snapshot()).toEqual({
    title: 'Agent title',
    body: 'Latest draft body.',
    previousEdits: [
      { text: 'PR titleMy titleCopy', lines: [], copy: 'Copy' },
      {
        text: 'BodyOriginal draft body.- My draft body.CopyBody copied',
        lines: [
          {
            text: 'Original draft body.',
            className:
              'review-document-previous-edit-line review-document-previous-edit-line--removed',
          },
          {
            text: '- My draft body.',
            className: 'review-document-previous-edit-line',
          },
        ],
        copy: 'Copy',
      },
    ],
    clipboardCalls: [['- My draft body.']],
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
  await renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
  )
  await editDraft('My title', '- My draft body.', 'My draft body.')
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
    title: container.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Draft title"]',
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
      'PR titleMy titleCopy',
      'BodyOriginal draft body.- My draft body.Copy',
      'PR titleSecond titleCopy',
      'BodyLatest draft body.Second draft body.Copy',
    ],
  })
})

it('opens the phone draft comparison from a PR conflict toast', async () => {
  let documentRequests = 0
  let actionRequested = false
  const onCloseSessionInfo = vi.fn<() => void>()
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
  await renderPanel(true, true, true, onCloseSessionInfo)
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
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
    await page.getByRole('tab', { name: 'Conversation' }).click()
  })
  const compareButton = container.querySelector<HTMLButtonElement>(
    '.async-action-item--toast button',
  )
  if (compareButton !== null) {
    act(() => {
      compareButton.click()
    })
  }

  const snapshot = () => ({
    toast: {
      title: container.querySelector('.async-action-item--toast strong')
        ?.textContent,
      message: normalizeToastMessage(
        container.querySelector(
          '.async-action-item--toast .async-action-item-content > span:not(.async-action-session)',
        )?.textContent ?? '',
      ),
    },
    panelOpen: container.querySelector('.session-review-panel') !== null,
    activeTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    sessionInfoCloseCalls: onCloseSessionInfo.mock.calls,
    comparison: {
      title: container.querySelector('.review-document-conflict h2')
        ?.textContent,
      subtitle: normalizeToastMessage(
        container.querySelector('.review-document-conflict-heading p')
          ?.textContent ?? '',
      ),
      rows: Array.from(
        container.querySelectorAll('.review-document-conflict-row'),
        (row) => ({
          field: row.querySelector('header strong')?.textContent,
          actor: row.querySelector('.review-document-conflict-actor')
            ?.textContent,
          values: Array.from(
            row.querySelectorAll('.review-document-conflict-value'),
            (value) => ({
              label: value.querySelector('strong')?.textContent,
              lines: Array.from(
                value.querySelectorAll('.review-document-conflict-line'),
                (line) => line.textContent,
              ),
            }),
          ),
        }),
      ),
      actions: Array.from(
        container.querySelectorAll('.review-document-conflict-actions button'),
        (button) => button.textContent,
      ),
      explanation: container.querySelector(
        '.review-document-conflict-actions p',
      )?.textContent,
    },
  })
  expect(snapshot()).toEqual({
    toast: {
      title: 'Did not create PR · draft was rewritten',
      message:
        'The agent rewrote this draft at <time>, after you opened it. Your edits are still in the panel. Compare them with the latest, pick one, then create the PR.',
    },
    panelOpen: true,
    activeTab: 'PR draft',
    sessionInfoCloseCalls: [[]],
    comparison: {
      title: 'Compare with the latest',
      subtitle:
        'Yours is what you have here. Latest is the file the agent saved at <time>.',
      rows: [
        {
          field: 'title',
          actor: 'You changed this · Keep will use Yours',
          values: [
            { label: 'Yours', lines: ['My title'] },
            { label: 'Latest', lines: ['Agent title'] },
          ],
        },
        {
          field: 'unchanged',
          actor: 'The agent changed this · Keep will use Latest',
          values: [
            { label: 'Yours', lines: ['Original value'] },
            { label: 'Latest', lines: ['Agent value'] },
          ],
        },
        {
          field: 'Body',
          actor: 'You changed this · Keep will use Yours',
          values: [
            { label: 'Yours', lines: ['My middle line.'] },
            { label: 'Latest', lines: ['Latest middle line.'] },
          ],
        },
      ],
      actions: ['Use latest and re-edit', 'Keep my version'],
      explanation:
        "Keep my version saves yours over the agent's changes. Use latest and re-edit loads the agent's file and keeps your edits to copy from.",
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
  await renderPanel(true)
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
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

it('keeps a loaded comparison visible when a focus refresh fails', async () => {
  let documentRequests = 0
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => {
      documentRequests += 1
      if (documentRequests === 1)
        return Promise.resolve(Response.json(baseDocument))
      if (documentRequests === 2) {
        return Promise.resolve(Response.json(latestDocument))
      }
      return Promise.resolve(
        Response.json(
          { error: 'The latest draft request failed.' },
          { status: 503 },
        ),
      )
    }),
  )
  await renderPanel()
  await waitForState(() => documentRequests === 1)
  await waitForState(
    () =>
      container.querySelector<HTMLTextAreaElement>(
        'textarea[aria-label="Draft title"]',
      )?.value === 'Original title',
  )
  await editDraft('My title', 'My draft body.')
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequests === 2)
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Compare' }).click()
    window.dispatchEvent(new Event('focus'))
    await new Promise((resolve) => window.setTimeout(resolve, 10))
  })
  await waitForState(() => documentRequests === 3)

  const snapshot = () => ({
    title: container.querySelector('.review-document-conflict h2')?.textContent,
    subtitle: normalizeToastMessage(
      container.querySelector('.review-document-conflict-heading p')
        ?.textContent ?? '',
    ),
    rows: Array.from(
      container.querySelectorAll('.review-document-conflict-row'),
      (row) => row.querySelector('header strong')?.textContent,
    ),
    status:
      container.querySelector('.review-document-conflict [role="status"]')
        ?.textContent ?? null,
    refreshError:
      container.querySelector('.review-document-refresh-error')?.textContent ??
      null,
    actions: Array.from(
      container.querySelectorAll('.review-document-conflict-actions button'),
      (button) => button.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    title: 'Compare with the latest',
    subtitle:
      'Yours is what you have here. Latest is the file the agent saved at <time>.',
    rows: ['title', 'unchanged', 'Body'],
    status:
      'Could not refresh the latest draft. Showing the last successfully loaded version: The latest draft request failed.',
    refreshError:
      'Could not refresh the latest draft. Showing the last successfully loaded version: The latest draft request failed.',
    actions: ['Use latest and re-edit', 'Keep my version'],
  })
})

it("keeps each session's draft edits while other screens are shown", async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => Promise.resolve(Response.json(baseDocument))),
  )
  await showSession('fixture-session')
  await waitForTitle('Original title')
  await editDraft('My title', 'My draft body.')
  await showSession(null)
  await showSession('other-session')
  await waitForTitle('Original title')
  const other = draftSnapshot()
  await showSession('fixture-session')

  const snapshot = () => ({ other, returned: draftSnapshot() })
  expect(snapshot()).toEqual({
    other: { title: 'Original title', body: 'Original draft body.' },
    returned: { title: 'My title', body: 'My draft body.' },
  })
})

it.each([
  {
    name: 'keeps unsaved edits and shows the rewrite band',
    edited: true,
    expected: {
      title: 'My title',
      body: 'My draft body.',
      band: 'Updated by the agent at <time> · your edits are keptCompare',
    },
  },
  {
    name: 'shows the latest draft without unsaved edits',
    edited: false,
    expected: { title: 'Agent title', body: 'Latest draft body.', band: '' },
  },
])(
  '$name when the agent rewrote the draft while away',
  async ({ edited, expected }) => {
    let served = baseDocument
    vi.stubGlobal(
      'fetch',
      vi.fn<typeof fetch>(() => Promise.resolve(Response.json(served))),
    )
    await showSession('fixture-session')
    await waitForTitle('Original title')
    if (edited) await editDraft('My title', 'My draft body.')
    await showSession(null)
    served = latestDocument
    await showSession('fixture-session')
    const band = () =>
      normalizeBannerText(
        container.querySelector('.review-document-conflict-band')
          ?.textContent ?? '',
      )
    await waitForState(
      () =>
        draftSnapshot().title === expected.title && band() === expected.band,
    )

    const snapshot = () => ({ ...draftSnapshot(), band: band() })
    expect(snapshot()).toEqual(expected)
  },
)

it('keeps the refusal of an action that finished while away', async () => {
  const action = deferredResponse()
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((_input, init) =>
      init?.method === 'POST'
        ? action.promise
        : Promise.resolve(Response.json(baseDocument)),
    ),
  )
  await showSession('fixture-session')
  await waitForTitle('Original title')
  await editDraft('My title', 'My draft body.')
  await clickButton('Create PR')
  await showSession(null)
  await respond(
    action,
    Response.json(
      { code: 'review_editor_unsaved', error: 'The editor has unsaved input.' },
      { status: 409 },
    ),
  )
  await showSession('fixture-session')

  const snapshot = () => ({
    ...draftSnapshot(),
    refusal: container.querySelector('.review-document-editor-unsaved strong')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    title: 'My title',
    body: 'My draft body.',
    refusal: 'Did not create PR · the editor in tmux has unsaved input',
  })
})

it('does not let a read started before a save finished overwrite it', async () => {
  const save = deferredResponse()
  const staleRead = deferredResponse()
  const savedDocument = {
    ...baseDocument,
    revision: 'fixture-revision-c',
    frontmatter: { ...baseDocument.frontmatter, title: 'My title' },
    body: 'My draft body.',
  }
  let documentRequests = 0
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((_input, init) => {
      if (init?.method === 'POST') return save.promise
      documentRequests += 1
      if (documentRequests === 1) {
        return Promise.resolve(Response.json(baseDocument))
      }
      return documentRequests === 2
        ? staleRead.promise
        : Promise.resolve(Response.json(savedDocument))
    }),
  )
  await showSession('fixture-session')
  await waitForTitle('Original title')
  await editDraft('My title', 'My draft body.')
  await clickButton('Save')
  await showSession(null)
  await showSession('fixture-session')
  await waitForState(() => documentRequests === 2)
  await respond(
    save,
    Response.json({ success: true, revision: 'fixture-revision-c' }),
  )
  await waitForState(() => documentRequests === 3)
  await respond(staleRead, Response.json(baseDocument))

  const snapshot = () => ({
    ...draftSnapshot(),
    status: container
      .querySelector('.review-document-panel')
      ?.getAttribute('data-status'),
  })
  expect(snapshot()).toEqual({
    title: 'My title',
    body: 'My draft body.',
    status: 'saved',
  })
})

it('loads the latest draft when a conflict arrives after returning', async () => {
  const action = deferredResponse()
  let documentRequests = 0
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((_input, init) => {
      if (init?.method === 'POST') return action.promise
      documentRequests += 1
      return Promise.resolve(
        Response.json(documentRequests === 1 ? baseDocument : latestDocument),
      )
    }),
  )
  await showSession('fixture-session')
  await waitForTitle('Original title')
  await editDraft('My title', 'My draft body.')
  await clickButton('Create PR')
  await showSession(null)
  await showSession('fixture-session')
  await waitForState(() => documentRequests === 2)
  await respond(
    action,
    Response.json(
      {
        code: 'review_document_changed',
        error: 'The draft changed after it was opened.',
      },
      { status: 409 },
    ),
  )
  await waitForState(() => documentRequests === 3)
  await clickButton('Compare')

  const snapshot = () => ({
    documentRequests,
    rows: Array.from(
      container.querySelectorAll('.review-document-conflict-row header strong'),
      (field) => field.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    documentRequests: 3,
    rows: ['title', 'unchanged', 'Body'],
  })
})

function normalizeBannerText(value: string) {
  return value.replace(/ at [^·]+ ·/u, ' at <time> ·')
}

function normalizeToastMessage(value: string) {
  return value.replace(/ at \d{2}:\d{2}/u, ' at <time>')
}
