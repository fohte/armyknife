import '#components/command-palette.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandPaletteResults } from '#components/command-palette-results'
import type { Session } from '#types'

const sails: Session = {
  id: 'session-sails',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Pick a color for the sails',
  preview: null,
  elapsedSeconds: 120,
  unread: false,
  task: {
    id: 'paper-boat',
    number: 7,
    title: 'Fold a paper boat',
    priority: 2,
  },
  repo: 'example/garden',
  branch: 'feature/sails',
  project: 'garden',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const meta = {
  component: CommandPaletteResults,
  args: {
    groups: [
      {
        heading: 'PROJECTS',
        items: [
          {
            type: 'project',
            id: 'project:garden',
            name: 'garden',
            sessions: [sails],
          },
        ],
      },
    ],
    onHover: () => undefined,
    onSelect: () => undefined,
  },
  decorators: [
    (Story) => (
      <div className="command-palette">
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof CommandPaletteResults>

export default meta
type Story = StoryObj<typeof meta>

export const Project: Story = {
  name: 'A project row has nothing at its right end',
}

export const Task: Story = {
  name: 'A task row shows its number, priority and session count',
  args: {
    groups: [
      {
        heading: 'TQ TASKS',
        items: [
          {
            type: 'task',
            id: 'task:paper-boat',
            task: {
              id: 'paper-boat',
              number: 7,
              title: 'Fold a paper boat',
              priority: 2,
            },
            sessions: [sails],
          },
        ],
      },
    ],
  },
}

export const SessionResult: Story = {
  name: 'A session row shows its status and task',
  args: {
    groups: [
      {
        heading: 'SESSIONS',
        items: [{ type: 'session', id: sails.id, session: sails }],
      },
    ],
  },
}

export const Command: Story = {
  name: 'A command row shows its description under its label',
  args: {
    groups: [
      {
        heading: 'COMMANDS',
        items: [
          {
            type: 'command',
            id: 'new-session',
            label: 'New session',
            description: 'Start Claude Code or Codex in a directory',
          },
        ],
      },
    ],
  },
}

export const NoResults: Story = {
  name: 'No matching rows says so',
  args: { groups: [] },
}
