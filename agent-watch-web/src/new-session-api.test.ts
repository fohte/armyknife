import { afterEach, expect, it, vi } from 'vitest'

import {
  getSessionDirectories,
  getSessionModelOptions,
  getSessionSkillSuggestions,
  getStartFromBranches,
  getStartFromPullRequests,
  launchSession,
} from '#new-session-api'

afterEach(() => {
  vi.unstubAllGlobals()
})

it('searches directory suggestions with the encoded query', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(
      JSON.stringify({
        directories: [
          {
            path: '/Users/example/work/service',
            displayPath: '~/work/service',
            source: 'recent',
            lastUsedAt: '2026-05-06T12:00:00Z',
          },
          { path: '/Users/example/work/handbook', source: 'repo' },
        ],
      }),
      { status: 200, headers: { 'content-type': 'application/json' } },
    ),
  )
  vi.stubGlobal('fetch', fetcher)

  const result = await getSessionDirectories('service docs')

  const snapshot = () => ({
    result: result.match(
      (value) => value,
      (error) => error.message,
    ),
    requests: fetcher.mock.calls,
  })
  expect(snapshot()).toEqual({
    result: [
      {
        path: '/Users/example/work/service',
        displayPath: '~/work/service',
        source: 'recent',
        lastUsedAt: '2026-05-06T12:00:00Z',
      },
      { path: '/Users/example/work/handbook', source: 'repo' },
    ],
    requests: [['/api/directories?q=service+docs']],
  })
})

it('rejects directory suggestions with a non-string last-used time', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(
      JSON.stringify({
        directories: [
          {
            path: '/Users/example/work/service',
            source: 'recent',
            lastUsedAt: 123,
          },
        ],
      }),
      { status: 200, headers: { 'content-type': 'application/json' } },
    ),
  )
  vi.stubGlobal('fetch', fetcher)

  const result = await getSessionDirectories('')

  expect(
    result.match(
      (directories) => ({ ok: true, directories }),
      (error) => ({ ok: false, message: error.message }),
    ),
  ).toEqual({ ok: false, message: 'The server returned an invalid response' })
})

it('loads skill suggestions for the selected engine and optional directory', async () => {
  const fetcher = vi.fn<typeof fetch>().mockImplementation(() =>
    Promise.resolve(
      new Response(JSON.stringify({ skills: [] }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    ),
  )
  vi.stubGlobal('fetch', fetcher)

  const claudeResult = await getSessionSkillSuggestions(
    'claude',
    '/Users/example/work/feature branch',
  )
  const codexResult = await getSessionSkillSuggestions('codex', null)

  const snapshot = () => ({
    results: [claudeResult, codexResult].map((result) =>
      result.match(
        (value) => value,
        (error) => error.message,
      ),
    ),
    requests: fetcher.mock.calls,
  })
  expect(snapshot()).toEqual({
    results: [[], []],
    requests: [
      [
        '/api/skill-suggestions?engine=claude&directory=%2FUsers%2Fexample%2Fwork%2Ffeature+branch',
      ],
      ['/api/skill-suggestions?engine=codex'],
    ],
  })
})

it('loads the model catalog for the selected engine', async () => {
  const modelOptions = {
    defaultModel: 'fixture-model-orbit',
    defaultEffort: 'medium',
    models: [
      {
        id: 'fixture-model-orbit',
        label: 'Orbit',
        defaultEffort: 'medium',
        efforts: ['low', 'medium', 'high'],
      },
    ],
  }
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(JSON.stringify(modelOptions), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  )
  vi.stubGlobal('fetch', fetcher)

  const result = await getSessionModelOptions('codex')

  const snapshot = () => ({
    result: result.match(
      (value) => value,
      (error) => error.message,
    ),
    requests: fetcher.mock.calls.map(([url]) => url),
  })
  expect(snapshot()).toEqual({
    result: modelOptions,
    requests: ['/api/model-options?engine=codex'],
  })
})

it('loads branches and pull requests for the selected directory', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          branches: [
            {
              name: 'feature/example',
              lastCommittedAt: '2026-05-06T11:00:00Z',
              hasWorktree: true,
              sessionIds: ['session-example'],
            },
          ],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    )
    .mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          pullRequests: [
            {
              number: 23,
              title: 'Add an example guard',
              url: 'https://github.com/example/repository/pull/23',
              branch: 'feature/example',
              isDraft: false,
              updatedAt: '2026-05-06T12:00:00Z',
            },
          ],
        }),
        { status: 200, headers: { 'content-type': 'application/json' } },
      ),
    )
  vi.stubGlobal('fetch', fetcher)

  const branches = await getStartFromBranches('/example/project path')
  const pullRequests = await getStartFromPullRequests('/example/project path')

  const snapshot = () => ({
    results: [
      branches.match(
        (value) => value,
        (error) => error.message,
      ),
      pullRequests.match(
        (value) => value,
        (error) => error.message,
      ),
    ],
    requests: fetcher.mock.calls,
  })
  expect(snapshot()).toEqual({
    results: [
      [
        {
          name: 'feature/example',
          lastCommittedAt: '2026-05-06T11:00:00Z',
          hasWorktree: true,
          sessionIds: ['session-example'],
        },
      ],
      [
        {
          number: 23,
          title: 'Add an example guard',
          url: 'https://github.com/example/repository/pull/23',
          branch: 'feature/example',
          isDraft: false,
          updatedAt: '2026-05-06T12:00:00Z',
        },
      ],
    ],
    requests: [
      ['/api/branches?directory=%2Fexample%2Fproject+path'],
      ['/api/pull-requests?directory=%2Fexample%2Fproject+path'],
    ],
  })
})

it('launches the selected engine and omits a blank initial message', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(JSON.stringify({ launchId: 'launch-fixture' }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  )
  vi.stubGlobal('fetch', fetcher)

  const result = await launchSession({
    directory: '/Users/example/work/service',
    engine: 'codex',
    worktree: true,
    branch: 'feature/example',
    initialMessage: '  ',
  })

  const snapshot = () => ({
    result: result.match(
      (value) => value,
      (error) => error.message,
    ),
    requests: fetcher.mock.calls,
  })
  expect(snapshot()).toEqual({
    result: { launchId: 'launch-fixture' },
    requests: [
      [
        '/api/sessions',
        {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({
            directory: '/Users/example/work/service',
            engine: 'codex',
            worktree: true,
            branch: 'feature/example',
          }),
        },
      ],
    ],
  })
})

it('includes the first message in the launch request', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(JSON.stringify({ launchId: 'launch-fixture' }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  )
  vi.stubGlobal('fetch', fetcher)

  const result = await launchSession({
    directory: '/Users/example/work/service',
    engine: 'claude',
    worktree: false,
    initialMessage: 'Add the retention option.',
  })
  const snapshot = () => ({
    result: result.match(
      (value) => value,
      (error) => error.message,
    ),
    requests: fetcher.mock.calls,
  })

  expect(snapshot()).toEqual({
    result: { launchId: 'launch-fixture' },
    requests: [
      [
        '/api/sessions',
        {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({
            directory: '/Users/example/work/service',
            engine: 'claude',
            worktree: false,
            initialMessage: 'Add the retention option.',
          }),
        },
      ],
    ],
  })
})

it('includes selected model and effort in the launch request', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(JSON.stringify({ launchId: 'launch-fixture' }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  )
  vi.stubGlobal('fetch', fetcher)

  await launchSession({
    directory: '/Users/example/work/service',
    engine: 'codex',
    worktree: false,
    model: 'fixture-model-orbit',
    reasoningEffort: 'xhigh',
  })

  expect(fetcher.mock.calls).toEqual([
    [
      '/api/sessions',
      {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
          directory: '/Users/example/work/service',
          engine: 'codex',
          worktree: false,
          model: 'fixture-model-orbit',
          reasoningEffort: 'xhigh',
        }),
      },
    ],
  ])
})

it.each([
  {
    name: 'includes encoded attachments in the launch request',
    attachments: [
      {
        name: 'brief.txt',
        mimeType: 'text/plain',
        size: 12,
        data: 'Zml4dHVyZSBieXRlcw==',
      },
    ],
    expectedAttachments: [
      {
        name: 'brief.txt',
        mimeType: 'text/plain',
        size: 12,
        data: 'Zml4dHVyZSBieXRlcw==',
      },
    ],
  },
  {
    name: 'omits an empty attachment list from the launch request',
    attachments: [],
    expectedAttachments: undefined,
  },
])('$name', async ({ attachments, expectedAttachments }) => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(
    new Response(JSON.stringify({ launchId: 'launch-fixture' }), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    }),
  )
  vi.stubGlobal('fetch', fetcher)

  const result = await launchSession({
    directory: '/Users/example/work/service',
    engine: 'claude',
    worktree: false,
    attachments,
  })
  const expectedBody = {
    directory: '/Users/example/work/service',
    engine: 'claude',
    worktree: false,
    ...(expectedAttachments === undefined
      ? {}
      : { attachments: expectedAttachments }),
  }
  const snapshot = () => ({
    result: result.match(
      (value) => value,
      (error) => error.message,
    ),
    requests: fetcher.mock.calls,
  })

  expect(snapshot()).toEqual({
    result: { launchId: 'launch-fixture' },
    requests: [
      [
        '/api/sessions',
        {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(expectedBody),
        },
      ],
    ],
  })
})
