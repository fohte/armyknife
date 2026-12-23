import type { Meta, StoryObj } from '@storybook/react-vite'

import type { AsyncActionStatus } from '#async-action-feedback'
import { SessionPullRequestRows } from '#components/session-pull-requests'
import type { PullRequest } from '#types'

const mergeablePullRequest: PullRequest = {
  number: 44,
  state: 'Open',
  owner: 'example-org',
  repo: 'example-repo',
  title: 'Prepare the release summary',
  headSha: 'fixture-mergeable-sha',
  ciState: 'Successful',
  isCurrentBranch: true,
}

const meta = {
  component: SessionPullRequestRows,
  args: {
    repo: 'example-org/example-repo',
    isMobile: false,
    pullRequests: [
      mergeablePullRequest,
      {
        number: 43,
        state: 'Open',
        owner: 'example-org',
        repo: 'example-infra',
        title: 'Add retry settings',
        ciState: 'Failed',
        isCurrentBranch: false,
      },
      {
        number: 41,
        state: 'Merged',
        owner: 'example-org',
        repo: 'example-repo',
        title: 'Record attempts',
        ciState: 'Successful',
        isCurrentBranch: false,
      },
    ],
    onMerge: () => undefined,
  },
  decorators: [
    (Story, { args }) => (
      <div
        className="session-info"
        data-size={args.isMobile ? 'phone' : 'desktop'}
        style={{ width: args.isMobile ? 390 : 300, height: 240 }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionPullRequestRows>

export default meta
type Story = StoryObj<typeof meta>

export const MergeableBlockedAndMerged: Story = {
  name: 'The rows offer Merge, explain a blocked merge and mark a merged one',
}

export const PhoneRows: Story = {
  name: 'The iPhone rows use the taller touch target',
  args: { isMobile: true },
}

export const MergeIsInProgress: Story = {
  name: 'The row disables Merge while the pull request is merging',
  args: {
    pullRequests: [mergeablePullRequest],
    mergeStatus: (): AsyncActionStatus => 'merging',
  },
}

export const MergeFailed: Story = {
  name: 'The row offers Retry after a merge fails',
  args: {
    pullRequests: [mergeablePullRequest],
    mergeStatus: (): AsyncActionStatus => 'mergeFailed',
  },
}
