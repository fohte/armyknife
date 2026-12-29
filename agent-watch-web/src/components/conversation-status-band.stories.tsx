import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationStatusBand } from '#components/conversation-status-band'
import type { ConversationStatusBandState } from '#components/conversation-status-band-state'
import { clockAt } from '#components/resting-clock-fixtures.test'

const meta = {
  component: ConversationStatusBand,
  args: {
    elapsedSeconds: 92,
    activeTool: undefined,
    backgroundTasks: [],
  },
  decorators: [
    (Story) => (
      <div style={{ width: '760px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof ConversationStatusBand>

export default meta
type Story = StoryObj<typeof meta>

const state = (
  kind: Exclude<ConversationStatusBandState['kind'], 'compacting'>,
  detail: string | null,
): ConversationStatusBandState => ({ kind, detail })

const compactingState = (
  startedAt: string,
  estimateSeconds?: number,
  mark?: ConversationStatusBandState['mark'],
): ConversationStatusBandState => ({
  kind: 'compacting',
  detail: null,
  startedAt,
  ...(estimateSeconds === undefined ? {} : { estimateSeconds }),
  ...(mark === undefined ? {} : { mark }),
})

const backgroundTasks = [
  {
    id: 'fixture-background-task-one',
    description: 'Rebuild the sample index',
    elapsedSeconds: 128,
    kind: 'background_task' as const,
  },
  {
    id: 'fixture-background-task-two',
    description: 'Check the sample bundle',
    elapsedSeconds: 62,
    kind: 'background_task' as const,
  },
]

export const TheSessionShowsItsActiveTool: Story = {
  name: 'The session shows its active tool in one line',
  args: {
    state: state('working', null),
    activeTool: { tool: 'exec', target: 'cargo test --package fictional' },
  },
}

export const TheWorkingStatusHasNoInlineDetail: Story = {
  name: 'The working row keeps its chevron at the right edge without an active tool',
  args: { state: state('working', null) },
}

export const TheMobileStatusRowUsesTheCompactHeight: Story = {
  name: 'The mobile status row fits within forty-four pixels',
  args: {
    state: state('waiting', 'Waiting for the sample check'),
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const TheActiveToolDetailsAreExpanded: Story = {
  name: 'The active tool details are expanded',
  args: {
    state: state('working', null),
    activeTool: { tool: 'exec', target: 'cargo test --package fictional' },
    defaultExpanded: true,
  },
}

// Local times and a fixed clock, so that screenshots show the same labels.
const resting = {
  args: {
    state: {
      kind: 'resting' as const,
      detail: null,
      rest: {
        since: new Date(2030, 4, 2, 14, 2).toISOString(),
        until: new Date(2030, 4, 2, 14, 32).toISOString(),
      },
    },
  },
  beforeEach: clockAt(14, 14),
}

export const TheSessionIsResting: Story = {
  ...resting,
  name: 'A resting session says when it resumes and how long is left',
}

export const TheRestingDetailsAreExpanded: Story = {
  name: 'The expanded rest says when it began and that a message ends it',
  ...resting,
  args: { ...resting.args, defaultExpanded: true },
}

const compactingClock = { beforeEach: clockAt(14, 14) }

export const TheConversationIsBeingSummarized: Story = {
  ...compactingClock,
  name: 'A running turn shows its elapsed time and usual duration',
  args: {
    state: compactingState(new Date(2030, 4, 2, 14, 12, 50).toISOString(), 120),
  },
}

export const AWaitingSessionKeepsItsHourglassWhileSummarized: Story = {
  ...compactingClock,
  name: 'A waiting session keeps its hourglass while work continues',
  args: {
    state: compactingState(
      new Date(2030, 4, 2, 14, 12, 50).toISOString(),
      120,
      'waiting',
    ),
    backgroundTasks: backgroundTasks.slice(0, 1),
  },
}

export const AQuestionSessionHasExceededItsUsualDuration: Story = {
  ...compactingClock,
  name: 'A session needing action keeps its estimate after exceeding it',
  args: {
    state: compactingState(
      new Date(2030, 4, 2, 14, 11, 25).toISOString(),
      120,
      'needs-action',
    ),
  },
}

export const ALaterSessionHasNoEstimate: Story = {
  ...compactingClock,
  name: 'A Later session shows elapsed time without an estimate',
  args: {
    state: compactingState(
      new Date(2030, 4, 2, 14, 12, 50).toISOString(),
      undefined,
      'later',
    ),
  },
}

export const ADoneSessionHasJustStartedCompacting: Story = {
  ...compactingClock,
  name: 'A done session keeps its check while compacting has just started',
  args: {
    state: compactingState(
      new Date(2030, 4, 2, 14, 13, 40).toISOString(),
      120,
      'done',
    ),
  },
}

export const BackgroundTasksAreRunning: Story = {
  name: 'Background tasks are summarized in one line',
  args: {
    state: state('background-tasks', 'Rebuild the sample index'),
    backgroundTasks,
  },
}

export const AllBackgroundTaskDetailsAreExpanded: Story = {
  name: 'The expanded status shows every background task',
  args: {
    state: state('background-tasks', 'Rebuild the sample index'),
    backgroundTasks,
    defaultExpanded: true,
  },
}

export const CritReviewIsWaiting: Story = {
  name: 'The session is waiting for a Crit review',
  args: { state: state('crit-review', 'crit · PR #318') },
}

export const CritReviewButtonFillsTheMobileWidth: Story = {
  name: 'The mobile review button fills the available width',
  args: {
    state: state('crit-review', 'crit · PR #318'),
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const CritReviewAndBackgroundTasksAreWaiting: Story = {
  name: 'The Crit review stays available while background tasks run',
  args: {
    state: state('crit-review', 'crit · PR #318'),
    backgroundTasks,
  },
}

export const OneDraftIsWaitingForReview: Story = {
  name: 'One PR draft is waiting for review with its branch',
  args: {
    state: state('draft-review', 'PR draft · feature/retry-limit'),
  },
}

export const MultipleDraftsAreWaitingForReview: Story = {
  name: 'Four drafts of different kinds are waiting for review',
  args: {
    state: state(
      'draft-review',
      '4 drafts · Issue comment, PR draft, Review replies, Draft',
    ),
  },
}

export const CritAndDraftReviewsAreWaiting: Story = {
  name: 'Crit and draft reviews are both waiting',
  args: {
    state: state(
      'draft-review',
      '4 drafts · Issue comment, PR draft, Review replies, Draft · crit · PR #742',
    ),
  },
}

export const NewIssueDraftsOfOneRepositoryAreWaitingForReview: Story = {
  name: 'Six new issue drafts of one repository are waiting for review',
  args: {
    state: state('draft-review', '6 new issues · example/web-app'),
  },
}

export const OneDraftIsWaitingForReviewOnMobile: Story = {
  name: 'The mobile band offers one issue comment draft for review',
  args: {
    state: state('draft-review', 'Issue comment · #1234'),
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const MultipleDraftsAreWaitingForReviewOnMobile: Story = {
  name: 'The mobile band shows the count of four drafts',
  args: {
    state: state(
      'draft-review',
      '4 drafts · Issue comment, PR draft, Review replies, Draft',
    ),
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const CritAndDraftReviewsAreWaitingOnMobile: Story = {
  name: 'The mobile band shows Crit and draft review waiting together',
  args: {
    state: state(
      'draft-review',
      '4 drafts · Issue comment, PR draft, Review replies, Draft · crit · PR #742',
    ),
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const AllCritBackgroundTasksAreExpanded: Story = {
  name: 'The Crit review shows every background task',
  args: {
    state: state('crit-review', 'crit · PR #318'),
    backgroundTasks,
    defaultBackgroundTasksExpanded: true,
  },
}

export const AQuestionNeedsAnAnswer: Story = {
  name: 'The question row points back to its conversation card',
  args: { state: state('question', 'Which retry interval should be used?') },
}

export const AQuestionShowsBackgroundTasks: Story = {
  name: 'The question row shows its background tasks on mobile',
  args: {
    state: state('question', 'Which retry interval should be used?'),
    backgroundTasks,
    defaultBackgroundTasksExpanded: true,
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const APermissionNeedsApproval: Story = {
  name: 'The permission row points back to its conversation card',
  args: { state: state('permission', 'Bash  cargo run --package fictional') },
}

export const APermissionShowsBackgroundTasks: Story = {
  name: 'The permission row shows its background tasks',
  args: {
    state: state('permission', 'Bash  cargo run --package fictional'),
    backgroundTasks,
    defaultBackgroundTasksExpanded: true,
  },
}

export const TheSessionIsWaitingForExternalWork: Story = {
  name: 'The external work reason is summarized in one line',
  args: { state: state('waiting', 'Waiting for the sample check') },
}

export const TheWaitingReasonIsExpanded: Story = {
  name: 'The full external work reason is expanded',
  args: {
    state: state('waiting', 'Waiting for the sample check to finish'),
    defaultExpanded: true,
  },
}

const linkedReason =
  'Waiting for the checks of https://example.com/example/service/pull/12 to pass before asking for a review'

export const TheWaitingReasonLinksAPage: Story = {
  name: 'A link in the external work reason stays on the one truncated line',
  args: { state: state('waiting', linkedReason) },
}

export const TheExpandedWaitingReasonLinksAPage: Story = {
  name: 'A link in the full external work reason has taller lines',
  args: { state: state('waiting', linkedReason), defaultExpanded: true },
}

export const IdleSessionsHaveNoBand: Story = {
  name: 'The idle session has no status band',
  args: { state: null },
}

const runningWork = [
  ...backgroundTasks,
  {
    id: 'fixture-subagent',
    description: 'Survey the sample retry rules',
    elapsedSeconds: 150,
    kind: 'subagent' as const,
  },
]

export const TheCompactingRunningWorkIsExpanded: Story = {
  ...compactingClock,
  name: 'The expanded compacting row lists its background tasks and subagent',
  args: {
    state: compactingState(new Date(2030, 4, 2, 14, 12, 50).toISOString(), 120),
    backgroundTasks: runningWork,
    defaultExpanded: true,
  },
}

export const OnlyASubagentIsRunning: Story = {
  name: 'Between turns, a lone subagent is labelled as a subagent and named',
  args: {
    state: state('background-tasks', null),
    backgroundTasks: runningWork.slice(2),
  },
}

export const ThePhoneShowsOnlyASubagent: Story = {
  name: 'The phone band labels and names a lone subagent between turns',
  args: {
    ...OnlyASubagentIsRunning.args,
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const ThePendingRestartCountsTheWorkOfTheTurn: Story = {
  name: 'A pending restart counts the background tasks and subagent of the turn',
  args: {
    state: state('working', null),
    activeTool: { tool: 'exec', target: 'cargo test --package fictional' },
    backgroundTasks: runningWork,
    restartPending: true,
  },
}

export const ThePhoneCountsTheWorkOfTheTurn: Story = {
  name: 'The phone band drops the elapsed time to fit the counts of the turn',
  args: {
    ...ThePendingRestartCountsTheWorkOfTheTurn.args,
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const ThePendingRestartListsTheWorkOfTheTurn: Story = {
  name: 'The opened counts list the command, background tasks, and subagent',
  args: {
    ...ThePendingRestartCountsTheWorkOfTheTurn.args,
    defaultExpanded: true,
  },
}

export const ThePhoneListsTheWorkOfTheTurn: Story = {
  name: 'The opened phone counts list the command, background tasks, and subagent',
  args: {
    ...ThePendingRestartListsTheWorkOfTheTurn.args,
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

export const ThePendingRestartCountsTheWorkBetweenTurns: Story = {
  name: 'Between turns, the background task count takes the place of the label',
  args: {
    state: state('background-tasks', null),
    backgroundTasks: runningWork,
    restartPending: true,
  },
}

export const ThePhoneCountsTheWorkBetweenTurns: Story = {
  name: 'The phone band counts background tasks and a subagent between turns',
  args: {
    ...ThePendingRestartCountsTheWorkBetweenTurns.args,
    isMobile: true,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px' }}>
        <Story />
      </div>
    ),
  ],
}

const phoneDecorators: Story['decorators'] = [
  (Story) => (
    <div style={{ width: '390px' }}>
      <Story />
    </div>
  ),
]

export const AProposalIsAwaitingAReply: Story = {
  name: 'A yellow square and label mark a session that stopped on a proposal',
  args: { state: state('proposal', 'Three sample retention plans are ready') },
}

export const ATodoIsAwaitingAReply: Story = {
  name: 'A yellow square and label mark a session that stopped on a to-do',
  args: { state: state('todo', 'Check the sample page on a real device') },
}

export const APlanIsAwaitingAReply: Story = {
  name: 'A yellow line and square mark a plan awaiting approval on its card',
  args: { state: state('plan', 'A sample plan to change retention in steps') },
}

export const AReviewIsStillAwaited: Story = {
  name: 'A yellow square and label mark a session stopped on a review without crit or drafts',
  args: {
    state: state('stopped-review', 'Opened the sample retention pull request'),
  },
}

export const TheSessionStoppedWithoutSayingWhy: Story = {
  name: 'A yellow square marks a session that stopped without saying why',
  args: { state: state('stopped', 'Fixed two sentences of the sample text') },
}

export const TheSessionStoppedOnAnError: Story = {
  name: 'A red square and label mark a session that stopped on an error',
  args: { state: state('error', 'API Error: Connection reset') },
}

export const TheSessionInLaterStillRunsWork: Story = {
  name: 'A gray square marks a Later session with running work',
  args: {
    state: state('later', 'Waiting for the sample check'),
    backgroundTasks: runningWork,
  },
}

export const TheSessionInLaterStoppedOnAnError: Story = {
  name: 'A red square marks a Later session that stopped on an error',
  args: {
    ...TheSessionInLaterStillRunsWork.args,
    state: { ...state('later', 'API Error: Connection reset'), mark: 'error' },
  },
}

export const ThePhoneListsWhatRunsInLater: Story = {
  name: 'The opened phone Later band lists what runs under the reason',
  args: {
    ...TheSessionInLaterStillRunsWork.args,
    isMobile: true,
    defaultExpanded: true,
  },
  decorators: phoneDecorators,
}

const longReason =
  'Waiting for an answer to the sample retention proposal before writing it to the settings file and updating the pull request'

export const AWaitingReasonCountsALoneSubagent: Story = {
  name: 'The cut waiting reason is followed by the count of a lone subagent',
  args: {
    state: state('waiting', longReason),
    backgroundTasks: runningWork.slice(2),
  },
}

export const AWaitingReasonCountsBothKinds: Story = {
  name: 'The cut waiting reason is followed by both counts',
  args: {
    state: state('waiting', longReason),
    backgroundTasks: runningWork,
  },
}

export const AWaitingReasonListsWhatRuns: Story = {
  name: 'The opened waiting band shows the whole reason above what runs',
  args: { ...AWaitingReasonCountsBothKinds.args, defaultExpanded: true },
}

export const ThePhoneCountsBothKindsUnderAWaitingReason: Story = {
  name: 'The phone band puts both counts under the waiting reason',
  args: { ...AWaitingReasonCountsBothKinds.args, isMobile: true },
  decorators: phoneDecorators,
}

export const ThePhoneListsWhatRunsUnderAWaitingReason: Story = {
  name: 'The opened phone band lists what runs under the waiting reason',
  args: { ...AWaitingReasonListsWhatRuns.args, isMobile: true },
  decorators: phoneDecorators,
}

export const AWaitWithoutAReasonCountsBothKinds: Story = {
  name: 'A wait without a reason shows both counts on the first line',
  args: { state: state('waiting', null), backgroundTasks: runningWork },
}

export const TheCritReviewCountsBothKinds: Story = {
  name: 'The Crit review button counts background tasks and a subagent',
  args: {
    state: state('crit-review', 'crit · PR #318'),
    backgroundTasks: runningWork,
  },
}

export const TheCritReviewCountsALoneSubagent: Story = {
  name: 'The Crit review button counts a lone subagent as a subagent',
  args: {
    state: state('crit-review', 'crit · PR #318'),
    backgroundTasks: runningWork.slice(2),
  },
}

export const ThePhoneStacksBothKindsOnTheReviewButton: Story = {
  name: 'The phone review band stacks both counts inside the button',
  args: { ...TheCritReviewCountsBothKinds.args, isMobile: true },
  decorators: phoneDecorators,
}

export const ThePhonePermissionStacksBothKinds: Story = {
  name: 'The phone permission row stacks both counts inside the button',
  args: {
    state: state('permission', 'Bash  cargo run --package fictional'),
    backgroundTasks: runningWork,
    isMobile: true,
  },
  decorators: phoneDecorators,
}
