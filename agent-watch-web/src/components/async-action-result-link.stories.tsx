import type { Meta, StoryObj } from '@storybook/react-vite'

import {
  resultFor,
  resultIssue,
  resultPullRequest,
  withGithubItem,
} from '#components/async-action-result-fixtures.test'
import { AsyncActionResultLink } from '#components/async-action-result-link'

const meta = {
  component: AsyncActionResultLink,
  args: { result: resultFor('Updated', resultIssue) },
} satisfies Meta<typeof AsyncActionResultLink>

export default meta
type Story = StoryObj<typeof meta>

export const Issue: Story = {
  name: 'A link to an issue has its state icon, ID and title',
  decorators: [withGithubItem(resultIssue)],
}

export const PullRequest: Story = {
  name: 'A link to a pull request has its state icon, ID and title',
  decorators: [withGithubItem(resultPullRequest)],
  args: { result: resultFor('Created', resultPullRequest) },
}

export const WithoutTitle: Story = {
  name: 'A link whose title could not be loaded has a gray icon and the ID',
  decorators: [withGithubItem()],
}
