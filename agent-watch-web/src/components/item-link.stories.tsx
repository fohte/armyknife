import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentProps } from 'react'

import { ItemLink } from '#components/item-link'
import type { ReferenceEntry } from '#reference-store'
import {
  createReferencedItemStores,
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

// Stands in for what the stores know about the item.
function withLookups(lookups: {
  task?: ReferenceEntry<ReferencedTask>
  github?: ReferenceEntry<ReferencedGithubItem>
}): NonNullable<Meta<typeof ItemLink>['render']> {
  return (args) => {
    const stores = createReferencedItemStores()
    return (
      <ReferencedItemsContext.Provider
        value={{
          tasks: { ...stores.tasks, get: () => lookups.task },
          github: { ...stores.github, get: () => lookups.github },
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
  name: 'A closed pull request has a violet cross',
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
  name: 'The card of a task shows its state, priority and labels',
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
