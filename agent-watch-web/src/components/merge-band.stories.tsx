import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentProps } from 'react'

import { EndedSessionBanner } from '#components/ended-session-banner'
import { MergeBand } from '#components/merge-band'

type MergeBandRow = ComponentProps<typeof MergeBand>['rows'][number]

const pullRequest = {
  number: 42,
  state: 'Open',
  owner: 'example-org',
  repo: 'example-service',
  title: 'Show delivery status in the session header',
  headSha: 'fixture-head-sha',
  ciState: 'Successful',
  isCurrentBranch: true,
} as const

const failedReason =
  'The base branch changed after confirmation. Refresh the pull request and retry the merge.'

const row = (status: MergeBandRow['status'], error?: string): MergeBandRow => ({
  pullRequest,
  status,
  ...(error === undefined ? {} : { error }),
})

const numberedRow = (
  number: number,
  status: MergeBandRow['status'] = 'ready',
  title = 'Update retry settings',
): MergeBandRow => ({
  pullRequest: { ...pullRequest, number, title },
  status,
  ...(status === 'mergeFailed' ? { error: failedReason } : {}),
})

const severalRows = [row('ready'), numberedRow(43)]

const mixedRows = [
  row('ready'),
  numberedRow(43),
  numberedRow(44, 'mergeFailed'),
  numberedRow(45, 'merging'),
  numberedRow(
    46,
    'queued',
    'Move the delivery retry policy into a shared module used by every worker',
  ),
  numberedRow(47),
  numberedRow(48),
  numberedRow(49),
  numberedRow(50),
]

const desktopDecorator: Decorator = (Story) => (
  <div className="conversation-pane" style={{ minHeight: 160, paddingTop: 24 }}>
    <Story />
  </div>
)

const phoneDecorator: Decorator = (Story) => (
  <div
    className="conversation-pane"
    data-mobile="true"
    style={{ width: 390, minHeight: 180, paddingTop: 24 }}
  >
    <Story />
  </div>
)

const meta = {
  component: MergeBand,
  parameters: { layout: 'fullscreen' },
  args: {
    rows: [row('ready')],
    repo: 'example-org/example-service',
    isMobile: false,
    onMerge: () => undefined,
    onRetry: () => undefined,
  },
  decorators: [desktopDecorator],
} satisfies Meta<typeof MergeBand>

export default meta
type Story = StoryObj<typeof meta>

export const ReadyToMerge: Story = {
  name: 'A mergeable pull request offers Merge',
}

export const PhoneReadyToMerge: Story = {
  name: 'The phone band offers Merge for a ready pull request',
  args: { isMobile: true },
  decorators: [phoneDecorator],
}

export const MergeIsInProgress: Story = {
  name: 'The band shows that the merge is in progress',
  args: { rows: [row('merging')] },
}

export const PhoneMergeIsInProgress: Story = {
  name: 'The phone band shows that the merge is in progress',
  args: { isMobile: true, rows: [row('merging')] },
  decorators: [phoneDecorator],
}

export const MergeIsQueued: Story = {
  name: 'The band shows that the merge is queued',
  args: { rows: [row('queued')] },
}

export const PhoneMergeIsQueued: Story = {
  name: 'The phone band shows that the merge is queued',
  args: { isMobile: true, rows: [row('queued')] },
  decorators: [phoneDecorator],
}

export const MergeFailedCanBeRetried: Story = {
  name: 'A failed merge shows its reason and a retry action',
  args: { rows: [row('mergeFailed', failedReason)] },
}

export const MergeFailedCannotBeRetried: Story = {
  name: 'A failed merge that cannot be retried shows its reason and no button',
  args: { rows: [{ ...row('mergeFailed', 'CI failed'), canRetry: false }] },
}

export const SeveralPullRequestsCanBeMerged: Story = {
  name: 'Several ready pull requests fold into one line that shows the first',
  args: { rows: severalRows },
}

export const PullRequestsInMixedStates: Story = {
  name: 'Pull requests in different states fold into one line of counts',
  args: { rows: mixedRows },
}

export const MergeListIsOpen: Story = {
  name: 'The open list puts the failed pull requests first above the line',
  args: { rows: mixedRows, defaultOpen: true },
}

export const AReadyMergeAppearsAboveAnEndedSession: Story = {
  name: 'The merge band appears above the ended session notice',
  render: (args) => (
    <>
      <MergeBand {...args} />
      <div style={{ marginTop: 12 }}>
        <EndedSessionBanner
          endedAt="2026-01-01T05:32:00.000Z"
          isMobile={false}
          isResuming={false}
          canResume
          onResume={() => undefined}
        />
      </div>
    </>
  ),
}

export const PhoneMergeFailedCanBeRetried: Story = {
  name: 'The phone band truncates a long failure reason',
  args: { isMobile: true, rows: [row('mergeFailed', failedReason)] },
  decorators: [phoneDecorator],
}

export const PhoneCanMergeSeveralPullRequests: Story = {
  name: 'The phone line cuts off the first of several ready pull requests',
  args: { isMobile: true, rows: severalRows },
  decorators: [phoneDecorator],
}

export const PhonePullRequestsInMixedStates: Story = {
  name: 'The phone line shortens the counts of different states',
  args: { isMobile: true, rows: mixedRows },
  decorators: [phoneDecorator],
}

export const PhoneMergeListIsOpen: Story = {
  name: 'The open phone list wraps titles and scrolls past its height limit',
  args: { isMobile: true, rows: mixedRows, defaultOpen: true },
  decorators: [phoneDecorator],
}
