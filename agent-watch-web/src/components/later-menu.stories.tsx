import type { Meta, StoryObj } from '@storybook/react-vite'

import { LaterMenu } from '#components/later-menu'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Session awaiting a decision',
  preview: null,
  elapsedSeconds: 120,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}
const laterSession: Session = { ...session, category: 'later', kind: null }

const meta = {
  component: LaterMenu,
  args: {
    session,
    laterTimes: {
      one_hour: { when: '16:00', deadline: '2030-03-04T16:00:00Z' },
      this_evening: { when: '19:00', deadline: '2030-03-04T19:00:00Z' },
      tomorrow: { when: 'Mon 9:00', deadline: '2030-03-05T09:00:00Z' },
      next_week: { when: 'Mon 11/16', deadline: '2030-11-16T09:00:00Z' },
      until_it_changes: { when: 'next activity', deadline: null },
    },
    laterTimesError: false,
    isSubmitting: false,
    onSelect: () => {},
    onOpenWaitPalette: () => {},
    onBackNow: () => {},
    onClose: () => {},
  },
} satisfies Meta<typeof LaterMenu>

export default meta
type Story = StoryObj<typeof meta>

const phoneFrame: NonNullable<Story['decorators']> = [
  (Story) => (
    <div
      className="story-mobile-layout"
      data-layout="mobile"
      style={{ width: '390px', height: '844px', position: 'relative' }}
    >
      <Story />
    </div>
  ),
]

export const MenuShowsSixChoices: Story = {
  name: 'The menu shows six choices after its five return times',
}

export const MenuShowsBackNow: Story = {
  args: { session: laterSession },
  name: 'The menu offers a way back now for a Later session',
}

export const IPhoneLaterSheet: Story = {
  name: 'The iPhone shows the wait palette action in the Later sheet',
  args: { isMobile: true },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetShowsBackNow: Story = {
  args: { isMobile: true, session: laterSession },
  name: 'The iPhone Later sheet offers the wait palette and Back now',
  decorators: phoneFrame,
}

export const IPhoneLaterSheetForWorkingSession: Story = {
  name: 'The iPhone Later sheet shows a round mark for a working session',
  args: {
    isMobile: true,
    session: {
      ...session,
      category: 'in_progress',
      activityStatus: 'working',
      kind: null,
    },
  },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetForDoneSession: Story = {
  name: 'The iPhone Later sheet shows a Done session in a dim color',
  args: {
    isMobile: true,
    session: { ...session, category: 'done', kind: null },
  },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetForFailedSession: Story = {
  name: 'The iPhone Later sheet shows a failed session in red',
  args: { isMobile: true, session: { ...session, kind: 'Error' } },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetForWaitingSession: Story = {
  name: 'The iPhone Later sheet shows a round gray mark for a waiting session',
  args: {
    isMobile: true,
    session: { ...session, category: 'waiting', kind: null },
  },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetForTodoSession: Story = {
  name: 'The iPhone Later sheet shows Todo in yellow',
  args: { isMobile: true, session: { ...session, kind: 'Todo' } },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetForStoppedSession: Story = {
  name: 'The iPhone Later sheet shows Stopped in yellow',
  args: { isMobile: true, session: { ...session, kind: 'Stopped' } },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetForFailedLaterSession: Story = {
  name: 'The iPhone Later sheet keeps a failed Later session gray',
  args: { isMobile: true, session: { ...laterSession, kind: 'Error' } },
  decorators: phoneFrame,
}

export const IPhoneLaterSheetWithLongTitle: Story = {
  name: 'The iPhone Later sheet cuts a long title off after the state',
  args: {
    isMobile: true,
    session: {
      ...session,
      title:
        'Decide how the imaginary delivery service should retry a parcel that nobody signed for',
    },
  },
  decorators: phoneFrame,
}

export const MenuLoadsReturnTimes: Story = {
  args: {
    laterTimes: null,
    laterTimesError: false,
  },
  name: 'The menu shows placeholders while return times load',
}

export const MenuCannotLoadReturnTimes: Story = {
  args: {
    laterTimes: null,
    laterTimesError: true,
  },
  name: 'The menu disables presets when return times are unavailable',
}

export const MenuSubmitting: Story = {
  args: {
    isSubmitting: true,
  },
  name: 'The menu disables actions while a request is pending',
}
