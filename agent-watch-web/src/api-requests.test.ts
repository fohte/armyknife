import { expect, it } from 'vitest'

import { errorFromResponse } from '#api-requests'

it('accepts close checks with changes and commits', async () => {
  const result = await errorFromResponse(
    new Response(
      JSON.stringify({
        error: 'Close blocked',
        code: 'close_blocked',
        checks: {
          path: '/fictional/worktree',
          files: ['src/fictional.rs'],
          changes: [{ status: 'M', path: 'src/fictional.rs' }],
          commits: [
            {
              sha: '1111111111111111111111111111111111111111',
              subject: 'preserve fictional work',
            },
          ],
          commitInspectionUnavailable: false,
          branch: 'feature/fictional',
          merged: false,
          reason: 'pull request is open',
          processes: [],
          processInspectionUnavailable: false,
          worktrees: [
            {
              sessionId: 'fictional-child',
              path: '/fictional/child-worktree',
              changes: [],
              commits: [
                {
                  sha: '2222222222222222222222222222222222222222',
                  subject: 'preserve fictional child work',
                },
              ],
              commitInspectionUnavailable: false,
              branch: 'feature/fictional-child',
            },
          ],
        },
      }),
      { status: 409 },
    ),
  ).match(
    (error) => ({
      message: error.message,
      code: error.code,
      checks: error.checks ?? null,
    }),
    (error) => ({ message: error.message, code: null, checks: null }),
  )

  expect(result).toEqual({
    message: 'Close blocked',
    code: 'close_blocked',
    checks: {
      path: '/fictional/worktree',
      files: ['src/fictional.rs'],
      changes: [{ status: 'M', path: 'src/fictional.rs' }],
      commits: [
        {
          sha: '1111111111111111111111111111111111111111',
          subject: 'preserve fictional work',
        },
      ],
      commitInspectionUnavailable: false,
      branch: 'feature/fictional',
      merged: false,
      reason: 'pull request is open',
      processes: [],
      processInspectionUnavailable: false,
      worktrees: [
        {
          sessionId: 'fictional-child',
          path: '/fictional/child-worktree',
          changes: [],
          commits: [
            {
              sha: '2222222222222222222222222222222222222222',
              subject: 'preserve fictional child work',
            },
          ],
          commitInspectionUnavailable: false,
          branch: 'feature/fictional-child',
        },
      ],
    },
  })
})

it.each([
  {
    kind: 'change',
    changes: [{ status: 'M' }],
    commits: [],
    commitInspectionUnavailable: false,
    worktrees: [],
  },
  {
    kind: 'commit',
    changes: [],
    commits: [{ sha: '1111111111111111111111111111111111111111' }],
    commitInspectionUnavailable: false,
    worktrees: [],
  },
  {
    kind: 'commit inspection status',
    changes: [],
    commits: [],
    commitInspectionUnavailable: 'unknown',
    worktrees: [],
  },
  {
    kind: 'change status',
    changes: [{ status: 'UU', path: 'src/fictional.rs' }],
    commits: [],
    commitInspectionUnavailable: false,
    worktrees: [],
  },
  {
    kind: 'descendant worktree change status',
    changes: [],
    commits: [],
    commitInspectionUnavailable: false,
    worktrees: [
      {
        sessionId: 'fictional-child',
        path: '/fictional/child-worktree',
        changes: [{ status: 'UU', path: 'src/fictional_child.rs' }],
        commits: [],
        commitInspectionUnavailable: false,
        branch: 'feature/fictional-child',
      },
    ],
  },
])(
  'rejects close checks with an invalid $kind',
  async ({ changes, commits, commitInspectionUnavailable, worktrees }) => {
    const result = await errorFromResponse(
      new Response(
        JSON.stringify({
          error: 'Close blocked',
          code: 'close_blocked',
          checks: {
            path: '/fictional/worktree',
            files: [],
            changes,
            commits,
            commitInspectionUnavailable,
            branch: 'feature/fictional',
            merged: false,
            reason: 'pull request is open',
            processes: [],
            processInspectionUnavailable: false,
            worktrees,
          },
        }),
        { status: 409 },
      ),
    ).match(
      (error) => ({ message: error.message, checks: error.checks ?? null }),
      (error) => ({ message: error.message, checks: null }),
    )

    expect(result).toEqual({ message: 'Close blocked', checks: null })
  },
)
