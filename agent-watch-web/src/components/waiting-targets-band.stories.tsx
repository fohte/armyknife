import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitingTargetsBand } from '#components/waiting-targets-band'
import type { UntilDoneTarget } from '#types'

const meta = {
  component: WaitingTargetsBand,
  decorators: [
    (Story, { args }) => (
      <div style={{ width: args.isMobile === true ? '390px' : '760px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof WaitingTargetsBand>

export default meta
type Story = StoryObj<typeof meta>

const merge: UntilDoneTarget = {
  id: 'fixture-pull-request',
  kind: 'github_pull_request',
  reference: 'https://github.com/example/service/pull/12',
  title: 'Bundle the sample retries',
  url: 'https://github.com/example/service/pull/12',
  state: 'waiting',
  condition: 'merged',
}
const task: UntilDoneTarget = {
  id: 'fixture-task',
  kind: 'tq_task',
  reference: '34',
  title: 'Read the sample retry limit from the settings',
  url: null,
  state: 'waiting',
}
const oneOfThreeDone: UntilDoneTarget[] = [
  {
    ...merge,
    id: 'fixture-merged-pull-request',
    reference: 'https://github.com/example/service/pull/11',
    title: 'Keep a record of the sample retries',
    url: 'https://github.com/example/service/pull/11',
    state: 'resolved',
  },
  merge,
  task,
]

export const APullRequestAwaitsItsMerge: Story = {
  name: 'The band waits for one pull request to be merged',
  args: { targets: [merge] },
}

export const APullRequestAwaitsItsApproval: Story = {
  name: 'The band waits for one pull request to be approved',
  args: { targets: [{ ...merge, condition: 'approved' }] },
}

export const ATaskAwaitsItsCompletion: Story = {
  name: 'The band waits for one tq task to be completed',
  args: { targets: [task] },
}

export const OneOfThreeTargetsIsDone: Story = {
  name: 'The band shows the next of three targets after one is done',
  args: { targets: oneOfThreeDone },
}

export const EveryTargetIsListed: Story = {
  name: 'The opened band lists all three targets',
  args: { targets: oneOfThreeDone, defaultExpanded: true },
}

export const APullRequestAwaitsItsMergeOnMobile: Story = {
  name: 'The mobile band waits for one pull request to be merged',
  args: { targets: [merge], isMobile: true },
}

export const APullRequestAwaitsItsApprovalOnMobile: Story = {
  name: 'The mobile band waits for one pull request to be approved',
  args: { targets: [{ ...merge, condition: 'approved' }], isMobile: true },
}

export const OneOfThreeTargetsIsDoneOnMobile: Story = {
  name: 'The mobile band shows the next of three targets after one is done',
  args: { targets: oneOfThreeDone, isMobile: true },
}

export const EveryTargetIsListedOnMobile: Story = {
  name: 'The opened mobile band lists all three targets and the resume note',
  args: { targets: oneOfThreeDone, isMobile: true, defaultExpanded: true },
}
