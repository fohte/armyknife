import type { Meta, StoryObj } from '@storybook/react-vite'

import { getCommandPaletteActions } from '#components/command-palette-actions'
import { CommandPaletteActionsSheet } from '#components/command-palette-actions-sheet'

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

const project = {
  type: 'project',
  id: 'project:garden',
  name: 'garden',
  sessions: [],
} satisfies Parameters<typeof getCommandPaletteActions>[0]

const command = {
  type: 'command',
  id: 'new-session',
  label: 'New session',
  description: 'Start Claude Code or Codex in a directory',
} satisfies Parameters<typeof getCommandPaletteActions>[0]

const meta = {
  component: CommandPaletteActionsSheet,
  args: {
    item: session,
    actions: getCommandPaletteActions(session, true),
    copyStatus: 'idle',
    onSelect: () => undefined,
    onCancel: () => undefined,
  },
  globals: { viewport: { value: 'mobile1' } },
} satisfies Meta<typeof CommandPaletteActionsSheet>

export default meta
type Story = StoryObj<typeof meta>

export const Session: Story = {
  name: 'The sheet of a session offers every action on it',
}

export const Task: Story = {
  name: 'The sheet of a task opens it in tq and cuts its long name short',
  args: { item: task, actions: getCommandPaletteActions(task) },
}

export const Project: Story = {
  name: 'The sheet of a project offers to show its sessions',
  args: { item: project, actions: getCommandPaletteActions(project) },
}

export const Command: Story = {
  name: 'The sheet of a command offers to run it',
  args: { item: command, actions: getCommandPaletteActions(command) },
}

export const OpeningTerminal: Story = {
  name: 'The terminal action of the sheet is disabled while the terminal opens',
  args: { pendingFocusSessionId: session.id },
}
