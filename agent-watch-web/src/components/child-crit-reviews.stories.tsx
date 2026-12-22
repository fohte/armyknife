import type { Meta, StoryObj } from '@storybook/react-vite'

import { ChildCritReviews } from '#components/child-crit-reviews'
import { sessionWaitingForCritReview } from '#components/child-crit-reviews-fixtures.test'

const oneReview = [sessionWaitingForCritReview('fixture-child-one')]
const severalReviews = [
  sessionWaitingForCritReview('fixture-child-one'),
  sessionWaitingForCritReview('fixture-child-two', {
    title: 'Add the fixture report to the weekly summary of the sample service',
    elapsedSeconds: 7_200,
  }),
  sessionWaitingForCritReview('fixture-child-three', {
    title: 'Rename the sample export',
    elapsedSeconds: 30,
  }),
]

const meta = {
  component: ChildCritReviews,
  args: {
    sessionId: 'fixture-parent',
    sessions: severalReviews,
    isMobile: false,
    onSelectSession: () => undefined,
  },
  decorators: [
    (Story, { args }) => (
      // The list opens upwards from the line.
      <div
        className={args.isMobile ? 'story-mobile-layout' : undefined}
        data-layout={args.isMobile ? 'mobile' : undefined}
        style={{
          width: args.isMobile ? '390px' : '760px',
          height: args.isMobile ? '844px' : '440px',
          position: 'relative',
          display: 'flex',
          flexDirection: 'column',
          justifyContent: 'flex-end',
          background: 'var(--aw-bg-app)',
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof ChildCritReviews>

export default meta
type Story = StoryObj<typeof meta>

export const OneChildWaitsForReview: Story = {
  name: 'The line names the only review that waits',
  args: { sessions: oneReview },
}

export const SeveralChildrenWaitForReview: Story = {
  name: 'The line counts the reviews when several wait',
}

export const TheListIsOpen: Story = {
  name: 'The open list starts with the review that has waited longest',
  args: { defaultOpen: true },
}

export const ThePhoneLineIsTaller: Story = {
  name: 'The phone line is tall enough to tap',
  args: { isMobile: true, sessions: oneReview },
}

export const ThePhoneSheetIsOpen: Story = {
  name: 'The phone list rises as a bottom sheet',
  args: { isMobile: true, defaultOpen: true },
}
