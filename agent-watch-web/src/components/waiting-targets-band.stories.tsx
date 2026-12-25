import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitingTargetsBand } from '#components/waiting-targets-band'
import type { BackgroundTask, UntilDoneTarget } from '#types'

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
const issue: UntilDoneTarget = {
  id: 'fixture-issue',
  kind: 'github_issue',
  reference: 'https://github.com/example/service/issues/5',
  title: 'Sample retries never stop',
  url: 'https://github.com/example/service/issues/5',
  state: 'waiting',
}
const closedWithoutMerging: UntilDoneTarget = { ...merge, state: 'failed' }
const allThreeDone: UntilDoneTarget[] = [
  { ...merge, state: 'resolved' },
  { ...issue, state: 'resolved' },
  { ...task, state: 'resolved' },
]
const oneOfTwoFailed: UntilDoneTarget[] = [
  { ...task, state: 'resolved' },
  closedWithoutMerging,
]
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

export const AnIssueAwaitsItsClose: Story = {
  name: 'The band waits for one issue to be closed',
  args: { targets: [issue] },
}

export const ThePullRequestWasMerged: Story = {
  name: 'The band says the pull request was merged',
  args: { targets: [{ ...merge, state: 'resolved' }] },
}

export const TheIssueWasClosed: Story = {
  name: 'The band says the issue was closed',
  args: { targets: [{ ...issue, state: 'resolved' }] },
}

export const ChangesWereRequested: Story = {
  name: 'The band says changes were requested',
  args: {
    targets: [{ ...merge, state: 'resolved', condition: 'changes_requested' }],
  },
}

export const ThePullRequestWasClosed: Story = {
  name: 'The band says the pull request was closed without merging',
  args: { targets: [closedWithoutMerging] },
}

export const ThePullRequestWasNotFound: Story = {
  name: 'The band says the pull request was not found',
  args: {
    targets: [
      {
        ...merge,
        title: 'example/service#12',
        state: 'failed',
        condition: 'not_found',
      },
    ],
  },
}

export const AllThreeTargetsAreDone: Story = {
  name: 'The band says all three targets are done',
  args: { targets: allThreeDone },
}

export const OneOfTwoTargetsFailed: Story = {
  name: 'The band links the failed one of two settled targets',
  args: { targets: oneOfTwoFailed },
}

export const TheFailedTargetIsListed: Story = {
  name: 'The opened band marks the failed target in red',
  args: { targets: oneOfTwoFailed, defaultExpanded: true },
}

export const ThePullRequestWasClosedOnMobile: Story = {
  name: 'The mobile band says the pull request was closed without merging',
  args: { targets: [closedWithoutMerging], isMobile: true },
}

export const AllThreeTargetsAreDoneOnMobile: Story = {
  name: 'The mobile band says all three targets are done and it is resuming',
  args: { targets: allThreeDone, isMobile: true },
}

const backgroundTasks: BackgroundTask[] = [
  {
    id: 'fixture-server-task',
    description: 'Run the sample server',
    elapsedSeconds: 760,
    kind: 'background_task',
  },
  {
    id: 'fixture-check-task',
    description: 'Check the sample updates',
    elapsedSeconds: 62,
    kind: 'background_task',
  },
]

export const OneTargetWithTasks: Story = {
  name: 'The band counts two background tasks while it waits for one pull request',
  args: { targets: [merge], backgroundTasks },
}

export const OneTargetWithTasksListed: Story = {
  name: 'The opened band lists the background tasks under the one pull request',
  args: { targets: [merge], backgroundTasks, defaultExpanded: true },
}

export const ThreeTargetsWithTasks: Story = {
  name: 'The band counts two background tasks while it waits for three targets',
  args: { targets: oneOfThreeDone, backgroundTasks },
}

export const ThreeTargetsWithTasksListed: Story = {
  name: 'The opened band lists three targets and two background tasks',
  args: { targets: oneOfThreeDone, backgroundTasks, defaultExpanded: true },
}

export const OneTargetWithTasksOnMobile: Story = {
  name: 'The mobile band counts two background tasks while it waits for one pull request',
  args: { targets: [merge], backgroundTasks, isMobile: true },
}

export const OneTargetWithTasksListedOnMobile: Story = {
  name: 'The opened mobile band lists the background tasks and the resume note for one pull request',
  args: {
    targets: [merge],
    backgroundTasks,
    isMobile: true,
    defaultExpanded: true,
  },
}

export const ThreeTargetsWithTasksOnMobile: Story = {
  name: 'The mobile band counts two background tasks while it waits for three targets',
  args: { targets: oneOfThreeDone, backgroundTasks, isMobile: true },
}

export const ThreeTargetsWithTasksListedOnMobile: Story = {
  name: 'The opened mobile band lists three targets, two background tasks and the resume note',
  args: {
    targets: oneOfThreeDone,
    backgroundTasks,
    isMobile: true,
    defaultExpanded: true,
  },
}

export const AllTargetsDoneWithTasksListedOnMobile: Story = {
  name: 'The opened mobile band says it is resuming while background tasks still run',
  args: {
    targets: allThreeDone,
    backgroundTasks,
    isMobile: true,
    defaultExpanded: true,
  },
}

const subagent: BackgroundTask = {
  id: 'fixture-subagent',
  description: 'Survey the sample retry rules',
  elapsedSeconds: 150,
  kind: 'subagent',
}
const bothKinds = [...backgroundTasks, subagent]

export const OneTargetWithASubagent: Story = {
  name: 'The band counts a lone subagent while it waits for one pull request',
  args: { targets: [merge], backgroundTasks: [subagent] },
}

export const OneTargetWithBothKinds: Story = {
  name: 'The band counts both kinds while it waits for one pull request',
  args: { targets: [merge], backgroundTasks: bothKinds },
}

export const OneTargetWithBothKindsListed: Story = {
  name: 'The opened band heads each kind under the one pull request',
  args: { ...OneTargetWithBothKinds.args, defaultExpanded: true },
}

export const OneTargetWithBothKindsOnMobile: Story = {
  name: 'The mobile band puts both counts on the second line',
  args: { ...OneTargetWithBothKinds.args, isMobile: true },
}

export const OneTargetWithBothKindsListedOnMobile: Story = {
  name: 'The opened mobile band heads each kind under the one pull request',
  args: { ...OneTargetWithBothKindsListed.args, isMobile: true },
}
