import type { Meta, StoryObj } from '@storybook/react-vite'

import { noNavFolds } from '#components/nav-folds-fixtures.test'
import { NavSessionList } from '#components/nav-session-list'
import type { Session } from '#types'

const DAY = 24 * 60 * 60

function session(id: string, overrides: Partial<Session>): Session {
  return {
    id,
    engine: 'claude',
    workType: 'development',
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: 'Sample session',
    preview: null,
    elapsedSeconds: 60,
    unread: false,
    task: null,
    repo: 'example/garden',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    ...overrides,
  }
}

const sessions = [
  session('planner', {
    title: 'Plan the watering schedule',
    category: 'needs_action',
    kind: 'Question',
    unread: true,
    isToday: true,
  }),
  session('sensor', {
    title: 'Read the soil sensor',
    ancestorSessionIds: ['planner'],
  }),
  session('pump', {
    title: 'Wait for the pump checks',
    category: 'waiting',
    ancestorSessionIds: ['planner'],
    elapsedSeconds: 2 * DAY,
  }),
  session('old-layout', {
    title: 'Sketch the bed layout',
    ancestorSessionIds: ['planner'],
    elapsedSeconds: 5 * DAY,
  }),
  session('seeds', { title: 'Sort the seed list', elapsedSeconds: 9 * DAY }),
  session('bench', {
    title: 'Measure the workbench',
    repo: 'example/workshop',
    category: 'later',
    elapsedSeconds: 2 * 60 * 60,
  }),
  session('notes', {
    title: 'Collect loose notes',
    repo: '',
    category: 'done',
  }),
]

const meta = {
  component: NavSessionList,
  args: {
    sessions,
    folds: noNavFolds,
    onSelectSession: () => undefined,
  },
  decorators: [
    // One frame for both widths: a phone frame nested in the desktop one
    // would overflow it.
    (Story, { parameters }) => {
      const mobile = parameters['isMobile'] === true
      return (
        <div
          className="agent-watch-nav"
          data-mobile={mobile}
          style={{ width: mobile ? 320 : 280 }}
        >
          <Story />
        </div>
      )
    },
  ],
} satisfies Meta<typeof NavSessionList>

export default meta
type Story = StoryObj<typeof meta>

export const Repositories: Story = {
  name: 'Sessions are grouped by repository with children indented and idle ones folded',
}

export const Expanded: Story = {
  name: 'An expanded repository ends with Show less',
  args: {
    folds: { ...noNavFolds, expandedMores: new Set(['repo:example/garden']) },
  },
}

export const Collapsed: Story = {
  name: 'A collapsed repository and a collapsed parent hide their rows',
  args: {
    folds: {
      ...noNavFolds,
      collapsedRepositories: new Set(['example/workshop']),
      collapsedParents: new Set(['planner']),
    },
  },
}

const delegated = [
  ...sessions,
  session('valve', {
    title: 'Check the valve timing',
    ancestorSessionIds: ['planner'],
    isDelegate: true,
  }),
  session('report', {
    title: 'Format the moisture report',
    category: 'done',
    ancestorSessionIds: ['planner'],
    isDelegate: true,
  }),
]

export const FoldedDelegates: Story = {
  name: 'Delegates that need nothing are folded into one row under their parent',
  args: { sessions: delegated },
}

export const ExpandedDelegates: Story = {
  name: 'An expanded delegates row lists them one level deeper',
  args: {
    sessions: delegated,
    folds: { ...noNavFolds, expandedDelegates: new Set(['planner']) },
  },
}

export const OpenIdleSession: Story = {
  name: 'The open session stays visible and shaded just above N more',
  args: {
    openSession: session('seeds', {
      title: 'Sort the seed list',
      elapsedSeconds: 9 * DAY,
    }),
  },
}

export const OpenEndedSession: Story = {
  name: 'An ended session keeps a check mark row in Starred and under its parent while open',
  args: {
    openSession: session('harvest', {
      title: 'Record the harvest',
      ancestorSessionIds: ['planner'],
      isEnded: true,
      isToday: true,
    }),
  },
}

export const LongNames: Story = {
  name: 'Long titles and shared repository names are cut off with an ellipsis',
  args: {
    sessions: [
      session('long', {
        title:
          'Rewrite the watering schedule so that every bed gets its own rule',
        repo: 'example-organization/a-repository-with-a-very-long-name',
      }),
      session('twin', {
        title: 'Compare the two gardens',
        repo: 'sample-organization/a-repository-with-a-very-long-name',
      }),
    ],
  },
}

export const Phone: Story = {
  name: 'Rows are taller in the phone navigation',
  parameters: { isMobile: true },
}
