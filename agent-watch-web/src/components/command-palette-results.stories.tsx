import '#components/command-palette.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import {
  buildCommandPaletteGroups,
  paletteSearchHits,
} from '#command-palette-model'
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

const invoices: Session = {
  ...sails,
  id: 'session-invoices',
  category: 'waiting',
  kind: null,
  title: 'Send the PM this week’s invoices',
  workType: 'project-management',
  workTypeNavLabel: 'PM',
  task: {
    id: 'paper-boat',
    number: 2048,
    title: 'Fold a paper boat',
    priority: 2,
  },
  tasks: [
    {
      id: 'paper-boat',
      number: 2048,
      title: 'Fold a paper boat',
      priority: 2,
    },
    {
      id: 'paper-kite',
      number: 2083,
      title: 'Fly a paper kite',
      priority: 2,
    },
  ],
  repo: 'example/orchard',
  branch: 'invoice-layout',
  project: 'Billing',
}

function searchArgs(query: string, list: readonly Session[] = [invoices]) {
  const results = buildCommandPaletteGroups(list, query, 'all', [])
  return {
    groups: results.groups,
    missing: results.missing,
    hits: paletteSearchHits(results),
  }
}

const phone = { viewport: { value: 'mobile1' } }

export const Fields: Story = {
  name: 'Matched characters are highlighted across fields',
  args: searchArgs('pm invoice example'),
}

export const FieldsPhone: Story = {
  ...Fields,
  name: 'Matched characters are highlighted on a phone',
  globals: phone,
}

export const HiddenTask: Story = {
  name: 'A session row swaps in the hidden task that matched',
  args: searchArgs('kite'),
}

export const HiddenTaskPhone: Story = {
  ...HiddenTask,
  name: 'A phone session row swaps in the hidden task that matched',
  globals: phone,
}

export const HiddenFields: Story = {
  name: 'A session row spells out the role, status and project that matched',
  args: searchArgs('management waiting billing'),
}

export const HiddenFieldsPhone: Story = {
  ...HiddenFields,
  name: 'A phone session row spells out the role, status and project',
  globals: phone,
}

export const TaskRepository: Story = {
  name: 'A task row names the repository that matched',
  args: searchArgs('#boat orchard'),
}

export const TaskRepositoryPhone: Story = {
  ...TaskRepository,
  name: 'A phone task row names the repository that matched',
  globals: phone,
}

export const TaskNumber: Story = {
  name: 'A task number highlights the matched digits',
  args: searchArgs('#20'),
}

export const TaskNumberPhone: Story = {
  ...TaskNumber,
  name: 'A phone task number highlights the matched digits',
  globals: phone,
}

export const TaskProject: Story = {
  name: 'A task row names the project that matched',
  args: searchArgs('#boat billing'),
}

export const TaskProjectPhone: Story = {
  ...TaskProject,
  name: 'A phone task row names the project that matched',
  globals: phone,
}

export const TaskRepositoryAndProject: Story = {
  name: 'A task row names the matched project after the repository',
  args: searchArgs('#boat orchard billing'),
}

export const TaskRepositoryAndProjectPhone: Story = {
  ...TaskRepositoryAndProject,
  name: 'A phone task row names the project after the repository',
  globals: phone,
}

export const SessionNumber: Story = {
  name: 'A session row highlights the matched digits of its task number',
  args: searchArgs('tq-20'),
}

export const SessionNumberPhone: Story = {
  ...SessionNumber,
  name: 'A phone session row highlights the matched task number digits',
  globals: phone,
}

const manyInvoices = Array.from({ length: 132 }, (_, index) => ({
  ...invoices,
  id: `session-invoices-${String(index)}`,
}))

export const CutGroup: Story = {
  name: 'A heading counts the rows when more than 50 matched',
  args: searchArgs('invoices', manyInvoices),
}

export const CutGroupPhone: Story = {
  ...CutGroup,
  name: 'A phone heading counts the rows when more than 50 matched',
  globals: phone,
}

export const MissingWord: Story = {
  name: 'A word that no row has is named above the other results',
  args: searchArgs('pm giraffe'),
}

export const MissingWordPhone: Story = {
  ...MissingWord,
  name: 'A phone list names a word that no row has above the results',
  globals: phone,
}

export const MissingWords: Story = {
  name: 'Several words that no row has wrap onto more lines',
  args: searchArgs(
    'pm giraffe accordion submarine thermometer lighthouse marmalade ' +
      'kaleidoscope pineapple telescope dragonfly chandelier harpsichord',
  ),
}

export const MissingWordsPhone: Story = {
  ...MissingWords,
  name: 'A phone list wraps several words that no row has',
  globals: phone,
}
