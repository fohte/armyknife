import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxFilterDialog } from '#components/inbox-filter-dialog'
import type { Session } from '#types'

const sessions: Session[] = [
  {
    id: 'sample-question',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    engine: 'claude',
    title: 'Check the request retry policy',
    preview: null,
    elapsedSeconds: 10,
    unread: true,
    task: {
      id: 'sample-task',
      number: 123,
      title: 'Improve request reliability',
      priority: 1,
    },
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'sample-review',
    category: 'later',
    isPaused: false,
    kind: 'Review',
    engine: 'codex',
    title: 'Review service changes',
    preview: null,
    elapsedSeconds: 20,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
]

const meta = {
  component: InboxFilterDialog,
  args: {
    sessions,
    query: 'kind:Question,Review',
    initialSelectedKey: 'kind',
    onQueryChange: () => undefined,
    onApply: () => undefined,
    onClose: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        style={{
          display: 'flex',
          width: '100vw',
          height: '100vh',
          background: 'var(--aw-bg-app)',
        }}
      >
        <div
          aria-hidden="true"
          style={{
            width: '240px',
            flex: '0 0 240px',
            background: 'var(--aw-bg-nav)',
          }}
        />
        <div
          style={{
            position: 'relative',
            width: 'calc(100vw - 240px)',
            height: '100%',
            background: 'var(--aw-bg-inbox)',
          }}
        >
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof InboxFilterDialog>

export default meta
type Story = StoryObj<typeof meta>

export const ProjectAndKindValuesAreSelected: Story = {
  name: 'The dialog shows selected kinds and their available counts',
}

const savedViews = [
  {
    id: '0',
    name: 'web-app reviews',
    query: 'project:web-app kind:Review',
    count: 1,
    countTone: null,
  },
  {
    id: '1',
    name: 'Questions',
    query: 'kind:Question',
    count: 1,
    countTone: 'needs-action' as const,
  },
]

export const SavedViewsAreListedFirst: Story = {
  name: 'The dialog opens on saved views with the first one highlighted',
  args: { query: '', initialSelectedKey: undefined, savedViews },
}

export const IPhoneSavedViewsAreListedFirst: Story = {
  name: 'The full screen iPhone filter lists saved views without a highlight',
  args: {
    query: '',
    initialSelectedKey: undefined,
    savedViews,
    mobile: true,
  },
  parameters: {
    overflowCheck: { ignoreSelectors: ['.inbox-filter-fields'] },
  },
}
