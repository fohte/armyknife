import { expect, it } from 'vitest'

import type { UntilDoneResult, UntilDoneTarget } from '#types'
import {
  untilDoneResultPreview,
  untilDoneTargetAction,
} from '#until-done-presentation'

const url = 'https://github.com/sample-org/demo-repo/pull/18'

const cases: {
  name: string
  condition?: UntilDoneTarget['condition']
  state: 'resolved' | 'failed'
  expected: string
}[] = [
  {
    name: 'a pull request that got changes requested',
    condition: 'changes_requested',
    state: 'resolved',
    expected: 'was not approved',
  },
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

function pullRequest(
  number: number,
  state: UntilDoneTarget['state'],
  condition: NonNullable<UntilDoneTarget['condition']>,
): UntilDoneTarget {
  const reference = `https://github.com/sample-org/demo-repo/pull/${String(number)}`
  return {
    id: reference,
    kind: 'github_pull_request',
    reference,
    title: 'Sample change',
    url: reference,
    state,
    condition,
  }
}

const previewCases: {
  name: string
  outcome: UntilDoneResult['outcome']
  targets: UntilDoneTarget[]
  expected: string
}[] = [
  {
    name: 'only the changes-requested pull requests of a resume',
    outcome: 'resumed',
    targets: [
      pullRequest(17, 'waiting', 'approved'),
      pullRequest(18, 'resolved', 'changes_requested'),
      pullRequest(19, 'resolved', 'merged'),
      pullRequest(20, 'resolved', 'changes_requested'),
    ],
    expected:
      'PR #18 was not approved, PR #20 was not approved · changes requested · resumed',
  },
  {
    name: 'every completed target when another one failed',
    outcome: 'failed',
    targets: [
      pullRequest(18, 'resolved', 'changes_requested'),
      pullRequest(19, 'failed', 'approved'),
    ],
    expected:
      '! PR #18 was not approved, PR #19 was closed without merging · Wait failed',
  },
]

it.each(previewCases)('previews $name', ({ outcome, targets, expected }) => {
  expect(
    untilDoneResultPreview({
      outcome,
      taskId: 'sample-task',
      targets,
      occurredAt: '2030-05-02T10:00:00.000Z',
    }),
  ).toBe(expected)
})
