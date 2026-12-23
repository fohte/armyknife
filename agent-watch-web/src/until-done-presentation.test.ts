import { expect, it } from 'vitest'

import type { PullRequestCondition } from '#types'
import { untilDoneTargetAction } from '#until-done-presentation'

const url = 'https://github.com/sample-org/demo-repo/pull/18'

const cases: {
  name: string
  condition?: PullRequestCondition
  state: 'resolved' | 'failed'
  expected: string
}[] = [
  {
    name: 'an approved pull request',
    condition: 'approved',
    state: 'resolved',
    expected: 'was approved',
  },
  {
    name: 'a merged pull request',
    condition: 'merged',
    state: 'resolved',
    expected: 'was merged',
  },
  {
    name: 'a pull request saved without a condition',
    state: 'resolved',
    expected: 'was merged',
  },
  {
    name: 'a pull request closed while waiting for approval',
    condition: 'approved',
    state: 'failed',
    expected: 'was closed without merging',
  },
]

it.each(cases)('describes $name', ({ condition, state, expected }) => {
  expect(
    untilDoneTargetAction({
      id: url,
      kind: 'github_pull_request',
      reference: url,
      title: 'Sample change',
      url,
      state,
      ...(condition === undefined ? {} : { condition }),
    }),
  ).toBe(expected)
})
