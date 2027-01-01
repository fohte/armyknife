import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitPalette } from '#components/wait-palette'
import {
  NO_TASK_SETUP,
  type WaitCandidate,
} from '#components/wait-palette-types'
import type { Session } from '#types'
import { searchWaitCandidates } from '#wait-palette-search'

const currentTask: WaitCandidate = {
  id: 'task-imaginary-launch',
  kind: 'task',
  number: 52,
  title: 'Prepare a fictional launch',
}

const relatedTask: WaitCandidate = {
  id: 'task-imaginary-system',
  kind: 'task',
  number: 73,
  title: 'Map an imaginary system',
  priority: 1,
  parentTaskNumber: 61,
}

const relatedPullRequest: WaitCandidate = {
  id: 'pr-paper-boat-release',
  kind: 'pull-request',
  number: 82,
  title: 'Ship an imaginary release',
  repository: 'paper-boat',
  ciState: 'InProgress',
}

const relatedSession: WaitCandidate = {
  id: 'session-imaginary-review',
  kind: 'session',
  title: 'Review the imaginary system',
  sessionDetails: {
    title: 'Review the imaginary system',
    category: 'in_progress',
    kind: null,
    elapsedSeconds: 1800,
    preview: null,
    task: {
      id: 'task-imaginary-system',
      number: 73,
      title: 'Map an imaginary system',
      priority: 1,
    },
    repo: 'paper-boat',
    branch: null,
    engine: 'claude',
    workType: 'development',
    workTypeDisplay: { icon: 'code', color: '#34d399' },
  },
}

const related: WaitCandidate[] = [
  relatedTask,
  relatedPullRequest,
  relatedSession,
]

const permissionsTask: WaitCandidate = {
  id: 'task-fictional-permissions',
  kind: 'task',
  number: 96,
  title: 'Redraw fictional permissions',
  repository: 'paper-boat',
  priority: 2,
}

const candidates: WaitCandidate[] = [
  permissionsTask,
  {
    id: 'pr-fictional-release',
    kind: 'pull-request',
    number: 103,
    title: 'Clarify an imaginary process',
    repository: 'paper-boat',
    ciState: 'Successful',
  },
  {
    id: 'issue-fictional-layout',
    kind: 'issue',
    number: 116,
    title: 'Improve an imaginary layout',
    repository: 'paper-boat',
  },
]

const recent: WaitCandidate[] = [
  {
    id: 'session-imaginary-setup',
    kind: 'session',
    title: 'Review an imagined setup',
    detail: 'paper-boat',
  },
  {
    id: 'task-fictitious-search',
    kind: 'task',
    number: 127,
    title: 'Improve fictional search',
    repository: 'paper-boat',
  },
]

const meta = {
  component: WaitPalette,
  parameters: {
    // The chip row scrolls sideways.
    overflowCheck: { ignoreSelectors: ['.wait-palette-selected'] },
  },
  args: {
    sessionTitle: 'Prepare an imaginary announcement',
    sessionCategory: 'in_progress',
    sessionTask: currentTask,
    linkedSessionCount: 2,
    candidates,
    relatedCandidates: related,
    recentCandidates: recent,
    selectedCandidates: [],
    query: '',
    onQueryChange: () => {},
    onActiveCandidateChange: () => {},
    onToggleCandidate: () => {},
    onRemoveCandidate: () => {},
    onWait: () => {},
    onCancel: () => {},
  },
} satisfies Meta<typeof WaitPalette>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopShowsRelatedAndRecentCandidates: Story = {
  name: 'The desktop palette groups related and recent work above the key hints',
}

export const DesktopShowsSelectedChips: Story = {
  name: 'The desktop palette shows selected items and the wait summary',
  args: {
    selectedCandidates: [relatedPullRequest, relatedTask],
  },
}

export const DesktopExplainsTaskWideLater: Story = {
  name: 'The desktop palette explains that both sessions on the task go to Later',
  args: {
    selectedCandidates: [relatedPullRequest],
  },
}

export const DesktopSearchGroupsCandidatesByType: Story = {
  name: 'The desktop palette groups search results by type',
  args: { query: 'imaginary' },
}

export const DesktopLoadsCandidates: Story = {
  name: 'The desktop palette shows a loading state while candidates arrive',
  args: { isLoading: true },
}

export const DesktopHasNoCandidates: Story = {
  name: 'The desktop palette explains when no candidates match',
  args: {
    candidates: [],
    relatedCandidates: [],
    recentCandidates: [],
  },
}

export const DesktopCannotLoadCandidates: Story = {
  name: 'The desktop palette reports when candidates cannot be loaded',
  args: {
    errors: [{ type: 'load', message: 'Could not load wait candidates.' }],
  },
}

export const DesktopWaitsForTheNewTask: Story = {
  name: 'The desktop picker keeps Wait off while the tq task is being created',
  args: {
    sessionTask: null,
    linkedSessionCount: 0,
    selectedCandidates: [relatedPullRequest],
    taskSetup: { ...NO_TASK_SETUP, pending: { type: 'create' } },
  },
}

export const DesktopListsTasksToLink: Story = {
  name: 'The desktop palette lists the open tq tasks to link',
  args: {
    sessionTask: null,
    linkedSessionCount: 0,
    taskSetup: {
      ...NO_TASK_SETUP,
      taskList: {
        query: '',
        status: 'ready',
        tasks: [
          {
            id: 'task-imaginary-plants',
            number: 64,
            title: 'Water the fictional plants',
            priority: 2,
            project: 'paper-boat',
            updatedAt: null,
          },
        ],
      },
    },
  },
}

export const DesktopExplainsWaitRequiresLinkedTask: Story = {
  name: 'The desktop palette explains that every session of the task waits with it',
  args: {
    sessionTask: null,
    linkedSessionCount: 0,
    candidates: [],
    relatedCandidates: [],
    recentCandidates: [],
  },
}

export const IPhoneShowsTheWaitPicker: Story = {
  name: 'The iPhone picker shows related work and a full-width Wait button without scope tabs or key hints',
  args: { isMobile: true },
  parameters: { viewport: { defaultViewport: 'mobile1' } },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{
          width: 'min(390px, 100vw)',
          height: 'min(844px, 100vh)',
          position: 'relative',
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const IPhoneShowsSelectedChips: Story = {
  name: 'The iPhone picker shows selected chips and the wait summary',
  args: {
    isMobile: true,
    selectedCandidates: [relatedPullRequest, relatedTask],
  },
  decorators: IPhoneShowsTheWaitPicker.decorators ?? [],
  parameters: IPhoneShowsTheWaitPicker.parameters ?? {},
}

const tasklessSession: WaitCandidate = {
  id: 'session-imaginary-sketch',
  kind: 'session',
  title: 'Sketch a fictional lighthouse',
  disabled: true,
  sessionDetails: {
    title: 'Sketch a fictional lighthouse',
    category: 'needs_action',
    kind: 'Plan',
    elapsedSeconds: 7200,
    preview: null,
    task: null,
    repo: 'paper-boat',
    branch: 'lighthouse-sketch',
    engine: 'codex',
    workType: 'research',
    workTypeDisplay: { icon: 'search', color: '#a78bfa' },
  },
}

const mixedRows = {
  relatedCandidates: [...related, tasklessSession],
  selectedCandidates: [relatedSession],
}

export const DesktopMixesSelectedAndTasklessSessions: Story = {
  name: 'The desktop palette aligns a picked session and a session without a task with the other rows',
  args: mixedRows,
}

export const IPhoneMixesSelectedAndTasklessSessions: Story = {
  name: 'The iPhone picker aligns a picked session and a session without a task with the other rows',
  args: { ...mixedRows, isMobile: true },
  decorators: IPhoneShowsTheWaitPicker.decorators ?? [],
  parameters: IPhoneShowsTheWaitPicker.parameters ?? {},
}

export const IPhoneExplainsWaitRequiresLinkedTask: Story = {
  name: 'The iPhone picker keeps Cancel visible without a search field',
  args: {
    isMobile: true,
    sessionTask: null,
    candidates: [],
    relatedCandidates: [],
    recentCandidates: [],
  },
  decorators: IPhoneShowsTheWaitPicker.decorators ?? [],
  parameters: IPhoneShowsTheWaitPicker.parameters ?? {},
}

const searchedSession: Session = {
  id: 'imaginary-polish',
  category: 'waiting',
  isPaused: false,
  kind: null,
  engine: 'claude',
  title: 'Polish a fictional lamp',
  preview: null,
  elapsedSeconds: 1800,
  unread: false,
  task: {
    id: 'task-imaginary-system',
    number: 73,
    title: 'Map an imaginary system',
    priority: 1,
  },
  repo: 'paper-boat',
  project: 'lantern',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const searched = searchWaitCandidates({
  text: 'lantern',
  taskOnly: false,
  relatedCandidates: [
    { ...relatedTask, title: 'Draw an imaginary lantern' },
    { ...relatedPullRequest, repository: 'example/lantern' },
  ],
  searchRecords: [],
  sessions: [
    {
      session: searchedSession,
      candidate: {
        id: 'session-imaginary-polish',
        kind: 'session',
        title: searchedSession.title,
        sessionDetails: searchedSession,
      },
    },
  ],
  ownTaskId: null,
  recentSessionIds: [],
})

export const DesktopSearchHighlightsMatches: Story = {
  name: 'The desktop search highlights what matched and adds the project of a session',
  args: { query: 'lantern', candidates: searched },
}

export const IPhoneSearchHighlightsMatches: Story = {
  name: 'The iPhone search highlights what matched and adds the project of a session',
  args: { query: 'lantern', candidates: searched, isMobile: true },
  decorators: IPhoneShowsTheWaitPicker.decorators ?? [],
  parameters: IPhoneShowsTheWaitPicker.parameters ?? {},
}
