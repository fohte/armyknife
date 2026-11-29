import type { Meta, StoryObj } from '@storybook/react-vite'

import { type WaitCandidate, WaitPalette } from '#components/wait-palette'

const currentTask: WaitCandidate = {
  id: 'task-release-notes',
  kind: 'task',
  number: 314,
  title: 'Prepare release notes',
}

const relatedTask: WaitCandidate = {
  id: 'task-api-guide',
  kind: 'task',
  number: 327,
  title: 'Document the public API',
  detail: 'Related task',
  status: 'in progress',
}

const relatedPullRequest: WaitCandidate = {
  id: 'pr-api-guide',
  kind: 'pull-request',
  number: 341,
  title: 'Add API reference examples',
  detail: 'example-org/product-docs',
  status: 'review requested',
}

const relatedSession: WaitCandidate = {
  id: 'session-api-guide',
  kind: 'session',
  title: 'Review API examples',
  detail: 'Another session in this task',
  waitsForTask: 'tq #327',
}

const related: WaitCandidate[] = [
  relatedTask,
  relatedPullRequest,
  relatedSession,
]

const permissionsTask: WaitCandidate = {
  id: 'task-permissions',
  kind: 'task',
  number: 333,
  title: 'Update permission guide',
  detail: 'example-org/product-docs',
  status: 'open',
}

const candidates: WaitCandidate[] = [
  permissionsTask,
  {
    id: 'pr-release',
    kind: 'pull-request',
    number: 349,
    title: 'Clarify the release process',
    detail: 'example-org/product-docs',
    status: 'checks passing',
  },
  {
    id: 'issue-sidebar',
    kind: 'issue',
    number: 366,
    title: 'Sidebar links need keyboard focus',
    detail: 'example-org/product-docs',
    status: 'open',
  },
]

const recent: WaitCandidate[] = [
  {
    id: 'session-deploy-guide',
    kind: 'session',
    title: 'Check deployment instructions',
    detail: 'example-org/product-docs',
  },
  {
    id: 'task-site-search',
    kind: 'task',
    number: 355,
    title: 'Improve documentation search',
    detail: 'example-org/product-docs',
  },
]

const meta = {
  component: WaitPalette,
  args: {
    sessionTitle: 'Write the release announcement',
    sessionTask: currentTask,
    candidates,
    relatedCandidates: related,
    recentCandidates: recent,
    selectedCandidates: [],
    query: '',
    activeScope: 'all',
    activeCandidateId: 'task-api-guide',
    onQueryChange: () => {},
    onScopeChange: () => {},
    onToggleCandidate: () => {},
    onRemoveCandidate: () => {},
    onWait: () => {},
    onCancel: () => {},
  },
} satisfies Meta<typeof WaitPalette>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopShowsRelatedAndRecentCandidates: Story = {
  name: 'The desktop palette groups related, matching, and recent work',
}

export const DesktopShowsSelectedChips: Story = {
  name: 'The desktop palette shows selected items as removable chips',
  args: {
    selectedCandidates: [relatedPullRequest, permissionsTask],
  },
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
  args: { errors: ['Could not load wait candidates.'] },
}

export const DesktopExplainsWaitRequiresLinkedTask: Story = {
  name: 'The desktop palette explains that waiting requires a linked tq task',
  args: {
    sessionTask: null,
    candidates: [],
    relatedCandidates: [],
    recentCandidates: [],
  },
}

export const IPhoneShowsTheWaitPicker: Story = {
  name: 'The iPhone picker shows related work and a bottom wait action',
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
  name: 'The iPhone picker shows selected chips above its candidate list',
  args: {
    isMobile: true,
    selectedCandidates: [relatedPullRequest, permissionsTask],
  },
  decorators: IPhoneShowsTheWaitPicker.decorators ?? [],
  parameters: IPhoneShowsTheWaitPicker.parameters ?? {},
}

export const IPhoneExplainsWaitRequiresLinkedTask: Story = {
  name: 'The iPhone picker explains that waiting requires a linked tq task',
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
