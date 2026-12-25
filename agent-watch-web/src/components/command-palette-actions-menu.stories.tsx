import '#components/command-palette.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { getCommandPaletteActions } from '#components/command-palette-actions'
import { CommandPaletteActionsMenu } from '#components/command-palette-actions-menu'

const project = {
  type: 'project',
  id: 'project:garden',
  name: 'garden',
  sessions: [],
} satisfies Parameters<typeof getCommandPaletteActions>[0]

const session = {
  type: 'session',
  id: 'session-paper-boat',
  session: {
    id: 'session-paper-boat',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Fold a paper boat',
    preview: null,
    elapsedSeconds: 8,
    unread: true,
    task: null,
    repo: 'example/garden',
    branch: null,
    canOpenInTerminal: true,
    project: 'garden',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
} satisfies Parameters<typeof getCommandPaletteActions>[0]

const task = {
  type: 'task',
  id: 'task:paper-boat',
  task: {
    id: 'paper-boat',
    number: 2048,
    title: 'Fold a fleet of paper boats before the garden pond freezes over',
    priority: 1,
  },
  sessions: [],
} satisfies Parameters<typeof getCommandPaletteActions>[0]

const command = {
  type: 'command',
  id: 'new-session',
  label: 'New session',
  description: 'Start Claude Code or Codex in a directory',
} satisfies Parameters<typeof getCommandPaletteActions>[0]

// The index of "Copy session ID" among the actions of a session.
const COPY_INDEX = 3

const meta = {
  component: CommandPaletteActionsMenu,
  args: {
    item: session,
    actions: getCommandPaletteActions(session, true),
    activeIndex: 0,
    modifierLabel: '⌘',
    copyStatus: 'idle',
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
} satisfies Meta<typeof CommandPaletteActionsMenu>

export default meta
type Story = StoryObj<typeof meta>

export const Session: Story = {
  name: 'A session offers every action on it',
}

export const Project: Story = {
  name: 'A project offers to show its sessions',
  args: { item: project, actions: getCommandPaletteActions(project) },
}

export const Task: Story = {
  name: 'A task opens in tq and its long name is cut short',
  args: { item: task, actions: getCommandPaletteActions(task) },
}

export const Command: Story = {
  name: 'A command offers to run',
  args: { item: command, actions: getCommandPaletteActions(command) },
}

export const OpeningTerminal: Story = {
  name: 'The terminal action is disabled while the terminal opens',
  args: { pendingFocusSessionId: session.id },
}

export const Copied: Story = {
  name: 'The copy action says the session ID was copied',
  args: { activeIndex: COPY_INDEX, copyStatus: 'copied' },
}

export const CopyFailed: Story = {
  name: 'The copy action says the copy failed',
  args: { activeIndex: COPY_INDEX, copyStatus: 'failed' },
}
