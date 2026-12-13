import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import { useSessionWorkType } from '#components/use-session-work-type'

let container: HTMLDivElement
let root: Root | null = null
const fetchMock = vi.fn()

const initialResponse = {
  status: {
    session_id: 'sample-session',
    engine: 'claude',
    work_type: null,
    pinned: false,
    persistent: null,
    current_skill_path: null,
    current_skill_version: null,
    version_in_context: null,
    context_skill_name: null,
    injected_at: null,
    delivery_next_part: null,
    delivery_parts: null,
    error: null,
    status: 'not_persistent',
  },
  workTypes: [{ name: 'sample-role', persistent: true }],
  skillModifiedAt: null,
}

const updatedResponse = {
  status: {
    ...initialResponse.status,
    work_type: 'sample-role',
    pinned: true,
    persistent: true,
    current_skill_path:
      '/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
    current_skill_version: 'abcdef0123456789',
    status: 'pending',
  },
  workTypes: initialResponse.workTypes,
  skillModifiedAt: '2026-12-01T10:51:00.000Z',
}

function response(value: unknown, status = 200) {
  return new Response(JSON.stringify(value), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })
}

function requireButton(testId: string) {
  const button = container.querySelector<HTMLButtonElement>(
    `[data-testid="${testId}"]`,
  )
  if (button === null) throw new Error(`Expected ${testId} button`)
  return button
}

function WorkTypeHarness() {
  const [refreshKey, setRefreshKey] = useState(0)
  const workType = useSessionWorkType({
    sessionId: 'sample-session',
    sessionTitle: 'Example session',
    refreshKey,
  })
  return (
    <div>
      <output data-testid="work-type-state">
        {workType.status === null
          ? 'loading'
          : `${workType.status.work_type ?? 'none'}:${workType.status.status}`}
      </output>
      <button
        data-testid="set-role"
        type="button"
        onClick={() => {
          workType.setWorkType('sample-role')
        }}
      >
        Set role
      </button>
      <button
        data-testid="refresh-session"
        type="button"
        onClick={() => {
          setRefreshKey((current) => current + 1)
        }}
      >
        Refresh session
      </button>
    </div>
  )
}

function renderHarness() {
  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <WorkTypeHarness />
      </AsyncActionFeedbackProvider>,
    )
  })
}

async function finishRequest() {
  await new Promise((resolve) => setTimeout(resolve, 0))
}

function workTypeSnapshot() {
  return {
    requests: fetchMock.mock.calls,
    status: container.querySelector('[data-testid="work-type-state"]')
      ?.textContent,
    error: container.querySelector('.async-action-error')?.textContent ?? null,
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('fetch', fetchMock)
  container = document.createElement('div')
  document.body.append(container)
  fetchMock.mockReset()
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('loads status for the open conversation and applies a selected work type', async () => {
  fetchMock
    .mockResolvedValueOnce(response(initialResponse))
    .mockResolvedValueOnce(response(updatedResponse))
  renderHarness()
  await act(async () => {
    await finishRequest()
  })
  await act(async () => {
    await userEvent.click(requireButton('set-role'))
    await finishRequest()
  })

  expect(workTypeSnapshot()).toEqual({
    requests: [
      ['/api/sessions/sample-session/work-type'],
      [
        '/api/sessions/sample-session/work-type',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ workType: 'sample-role' }),
        },
      ],
    ],
    status: 'sample-role:pending',
    error: null,
  })
})

it('reloads work type status when the selected session revision changes', async () => {
  fetchMock
    .mockResolvedValueOnce(response(initialResponse))
    .mockResolvedValueOnce(response(updatedResponse))
  renderHarness()
  await act(async () => {
    await finishRequest()
  })
  await act(async () => {
    await userEvent.click(requireButton('refresh-session'))
    await finishRequest()
  })

  expect(workTypeSnapshot()).toEqual({
    requests: [
      ['/api/sessions/sample-session/work-type'],
      ['/api/sessions/sample-session/work-type'],
    ],
    status: 'sample-role:pending',
    error: null,
  })
})

it('keeps the current status visible while the same conversation reloads', async () => {
  let resolveRefresh: ((value: Response) => void) | undefined
  fetchMock
    .mockResolvedValueOnce(response(updatedResponse))
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveRefresh = resolve
        }),
    )
  renderHarness()
  await act(async () => {
    await finishRequest()
  })
  await act(async () => {
    await userEvent.click(requireButton('refresh-session'))
  })

  expect(workTypeSnapshot()).toEqual({
    requests: [
      ['/api/sessions/sample-session/work-type'],
      ['/api/sessions/sample-session/work-type'],
    ],
    status: 'sample-role:pending',
    error: null,
  })

  await act(async () => {
    resolveRefresh?.(response(updatedResponse))
    await finishRequest()
  })
})

it('clears the role status when a refreshed status request fails', async () => {
  fetchMock
    .mockResolvedValueOnce(response(updatedResponse))
    .mockResolvedValueOnce(response({ error: 'Status unavailable' }, 500))
  renderHarness()
  await act(async () => {
    await finishRequest()
  })
  await act(async () => {
    await userEvent.click(requireButton('refresh-session'))
    await finishRequest()
  })

  expect(workTypeSnapshot()).toEqual({
    requests: [
      ['/api/sessions/sample-session/work-type'],
      ['/api/sessions/sample-session/work-type'],
    ],
    status: 'loading',
    error: null,
  })
})

it('shows the server reason when a work type update is rejected', async () => {
  fetchMock
    .mockResolvedValueOnce(response(initialResponse))
    .mockResolvedValueOnce(
      response(
        {
          error:
            'unknown work type `sample-role`; available work types: sample-review',
        },
        400,
      ),
    )
  renderHarness()
  await act(async () => {
    await finishRequest()
  })
  await act(async () => {
    await userEvent.click(requireButton('set-role'))
    await finishRequest()
  })

  expect(workTypeSnapshot()).toEqual({
    requests: [
      ['/api/sessions/sample-session/work-type'],
      [
        '/api/sessions/sample-session/work-type',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ workType: 'sample-role' }),
        },
      ],
    ],
    status: 'none:not_persistent',
    error:
      'unknown work type `sample-role`; available work types: sample-review',
  })
})
