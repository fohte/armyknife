import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentProps } from 'react'

import { ItemLink } from '#components/item-link'
import { fewSessions } from '#components/task-sessions-fixtures.test'
import type { ReferenceEntry } from '#reference-store'
import {
  createReferencedItemStores,
  type ReferencedCard,
  type ReferencedGithubItem,
  ReferencedItemsContext,
  type ReferencedTask,
} from '#referenced-items'

const task: ReferencedTask = {
  number: 2048,
  title: 'Pass the retry limit through the config',
  state: 'todo',
  priority: 2,
  labels: ['notify', 'config'],
}

const issue = {
  reference: 'sample-org/example-service#2050',
  title: 'Failed notifications are dropped',
  kind: 'issue',
  state: 'open',
} satisfies ReferencedGithubItem

const pullRequest = {
  reference: 'sample-org/example-service#2061',
  title: 'Move notification retries into retry()',
  kind: 'pull_request',
  state: 'open',
} satisfies ReferencedGithubItem

function githubArgs({ reference }: ReferencedGithubItem) {
  return {
    reference: { kind: 'github', text: reference },
    children: reference,
  } satisfies Partial<ComponentProps<typeof ItemLink>>
}

const proposal = {
  reference: 'fixture-session/proposal-4',
  title: 'Choose where the retry limit lives',
  state: 'waiting',
  options: [
    { label: 'In the config file', chosen: false },
    { label: 'As an argument of retry()', chosen: false },
  ],
} satisfies ReferencedCard

const answeredProposal = {
  ...proposal,
  state: 'answered',
  resolvedAt: '2026-01-15T09:30:00Z',
  options: [
    { label: 'In the config file', chosen: true },
    { label: 'As an argument of retry()', chosen: false },
  ],
} satisfies ReferencedCard

const todo = {
  reference: 'fixture-session/todo-2',
  title: 'Check the retry limit on staging',
  state: 'waiting',
  detail: 'Send a failing notification and count the attempts in the log.',
} satisfies ReferencedCard

function cardArgs(type: 'proposal' | 'todo', seq: number) {
  const text = `${type}-${String(seq)}`
  return {
    reference: {
      kind: 'card',
      text,
      sessionId: 'fixture-session',
      type,
      seq,
    },
    children: text,
  } satisfies Partial<ComponentProps<typeof ItemLink>>
}

// One object for every read: a new one each time would render forever.
const taskSessions = {
  status: 'found' as const,
  value: { number: task.number, sessions: fewSessions() },
}

// Stands in for what the stores know about the item.
function withLookups(lookups: {
  task?: ReferenceEntry<ReferencedTask>
  github?: ReferenceEntry<ReferencedGithubItem>
  card?: ReferenceEntry<ReferencedCard>
}): NonNullable<Meta<typeof ItemLink>['render']> {
  return (args) => {
    const stores = createReferencedItemStores()
    return (
      <ReferencedItemsContext.Provider
        value={{
          tasks: { ...stores.tasks, get: () => lookups.task },
          taskIds: stores.taskIds,
          taskSessions: { ...stores.taskSessions, get: () => taskSessions },
          github: { ...stores.github, get: () => lookups.github },
          cards: { ...stores.cards, get: () => lookups.card },
        }}
      >
        <ItemLink {...args} />
      </ReferencedItemsContext.Provider>
    )
  }
}

const foundTask = (value: ReferencedTask) =>
  withLookups({ task: { status: 'found', value } })

const foundGithub = (value: ReferencedGithubItem) =>
  withLookups({ github: { status: 'found', value } })

const foundCard = (value: ReferencedCard) =>
  withLookups({ card: { status: 'found', value } })

const meta = {
  component: ItemLink,
  args: {
    reference: { kind: 'task', text: 'tq-2048', number: '2048' },
    children: 'tq-2048',
    display: 'title',
  },
  render: foundTask(task),
} satisfies Meta<typeof ItemLink>

export default meta
type Story = StoryObj<typeof meta>

export const TaskToDo: Story = {
  name: 'An open task has a white box, its number and its title',
}

export const TaskCompleted: Story = {
  render: foundTask({ ...task, state: 'completed' }),
  name: 'A completed task has a green check',
}

export const TaskNotPlanned: Story = {
  render: foundTask({ ...task, state: 'not_planned' }),
  name: 'A task that will not be done has a gray cross',
}

export const TaskDuplicate: Story = {
  render: foundTask({ ...task, state: 'duplicate' }),
  name: 'A duplicate task has two gray boxes',
}

export const PullRequestOpen: Story = {
  render: foundGithub(pullRequest),
  args: githubArgs(pullRequest),
  name: 'An open pull request has a green branch',
}

export const PullRequestDraft: Story = {
  render: foundGithub({ ...pullRequest, state: 'draft' }),
  args: githubArgs(pullRequest),
  name: 'A draft pull request has a gray dashed branch',
}

export const PullRequestMerged: Story = {
  render: foundGithub({ ...pullRequest, state: 'merged' }),
  args: githubArgs(pullRequest),
  name: 'A merged pull request has a violet merge',
}

export const PullRequestClosed: Story = {
  render: foundGithub({ ...pullRequest, state: 'closed' }),
  args: githubArgs(pullRequest),
  name: 'A closed pull request has a red cross',
}

export const IssueOpen: Story = {
  render: foundGithub(issue),
  args: githubArgs(issue),
  name: 'An open issue has a green ring with a dot',
}

export const IssueClosed: Story = {
  render: foundGithub({ ...issue, state: 'closed' }),
  args: githubArgs(issue),
  name: 'A closed issue has a violet ring with a check',
}

export const MentionedAgain: Story = {
  args: { display: 'number' },
  name: 'A later mention in the same message has no title',
}

export const AsWritten: Story = {
  args: { display: 'written' },
  name: 'Inside code the link keeps the characters as written',
}

export const TaskLookingUp: Story = {
  render: withLookups({ task: { status: 'loading' } }),
  name: 'A task being looked up has a gray box and its number',
}

export const GithubLookingUp: Story = {
  render: withLookups({ github: { status: 'loading' } }),
  args: githubArgs(pullRequest),
  name: 'A GitHub reference being looked up has a gray hash mark',
}

export const Missing: Story = {
  render: withLookups({ task: { status: 'missing' } }),
  name: 'A task that does not exist stays as plain text',
}

export const TaskCardIsOpen: Story = {
  args: { open: true },
  name: 'The card of a task shows its state, priority, labels and sessions',
}

export const TaskWithoutPriorityOrLabels: Story = {
  render: foundTask({ ...task, priority: null, labels: [] }),
  args: { open: true },
  name: 'The card leaves out a missing priority and labels',
}

export const PullRequestCardIsOpen: Story = {
  render: foundGithub(pullRequest),
  args: { ...githubArgs(pullRequest), open: true },
  name: 'The card of a pull request says that it is one',
}

export const ClosedPullRequestCardIsOpen: Story = {
  render: foundGithub({ ...pullRequest, state: 'closed' }),
  args: { ...githubArgs(pullRequest), open: true },
  name: 'The card of a closed pull request names its state in red',
}

export const IssueCardIsOpen: Story = {
  render: foundGithub({ ...issue, state: 'closed' }),
  args: { ...githubArgs(issue), open: true },
  name: 'The card of a closed issue names it an issue',
}

export const CardIsLoading: Story = {
  render: withLookups({ task: { status: 'loading' } }),
  args: { open: true },
  name: 'The card shows placeholders while the task is looked up',
}

export const CardFailed: Story = {
  render: withLookups({ github: { status: 'failed' } }),
  args: { ...githubArgs(pullRequest), open: true },
  name: 'A failed lookup says so in the card and keeps the link',
}

export const SheetIsOpen: Story = {
  args: { open: true, sheet: true },
  name: 'On a phone the card has a button that opens the task',
}

export const ProposalWaiting: Story = {
  render: foundCard(proposal),
  args: cardArgs('proposal', 4),
  name: 'A proposal that waits for an answer has an orange branch',
}

export const ProposalAnswered: Story = {
  render: foundCard(answeredProposal),
  args: cardArgs('proposal', 4),
  name: 'An answered proposal has a white check',
}

export const TodoWaiting: Story = {
  render: foundCard(todo),
  args: cardArgs('todo', 2),
  name: 'A to-do that waits for the user has an orange list',
}

export const TodoDone: Story = {
  render: foundCard({ ...todo, state: 'done' }),
  args: cardArgs('todo', 2),
  name: 'A finished to-do has a green check',
}

export const TodoWithdrawn: Story = {
  render: foundCard({ ...todo, state: 'withdrawn' }),
  args: cardArgs('todo', 2),
  name: 'A withdrawn to-do has a gray slash',
}

export const WaitingProposalCardIsOpen: Story = {
  render: foundCard(proposal),
  args: { ...cardArgs('proposal', 4), open: true },
  name: 'The card of a waiting proposal lists its options and offers to answer',
}

export const AnsweredProposalCardIsOpen: Story = {
  render: foundCard(answeredProposal),
  args: { ...cardArgs('proposal', 4), open: true },
  name: 'The card of an answered proposal marks the chosen option and says when',
}

export const TodoCardIsOpen: Story = {
  render: foundCard(todo),
  args: { ...cardArgs('todo', 2), open: true },
  name: 'The card of a waiting to-do shows its detail',
}

export const DoneTodoCardIsOpen: Story = {
  render: foundCard({
    ...todo,
    state: 'done',
    resolvedAt: '2026-01-15T09:30:00Z',
  }),
  args: { ...cardArgs('todo', 2), open: true },
  name: 'The card of a finished to-do offers to go to it',
}

export const ProposalSheetIsOpen: Story = {
  render: foundCard(answeredProposal),
  args: { ...cardArgs('proposal', 4), open: true, sheet: true },
  name: 'On a phone the card of a proposal has a button that goes to it',
}

const markedProposal = {
  ...proposal,
  title:
    'Raise the limit of `retry()` in https://github.com/sample-org/example-service/pull/2061, or split it into tq-2048',
} satisfies ReferencedCard

export const ProposalTitleWithMarks: Story = {
  render: foundCard(markedProposal),
  args: cardArgs('proposal', 4),
  name: 'A proposal link shows the code and reference IDs of its title',
}

export const ProposalTitleWithMarksCardIsOpen: Story = {
  render: foundCard(markedProposal),
  args: { ...cardArgs('proposal', 4), open: true },
  name: 'The card of a proposal shows the code and reference IDs of its title',
}

export const ProposalTitleWithMarksSheetIsOpen: Story = {
  render: foundCard(markedProposal),
  args: { ...cardArgs('proposal', 4), open: true, sheet: true },
  name: 'On a phone the sheet shows the code and reference IDs of a proposal title',
}
