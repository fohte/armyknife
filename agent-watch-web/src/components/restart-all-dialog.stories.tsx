import type { Meta, StoryObj } from '@storybook/react-vite'

import { RestartAllDialog } from '#components/restart-all-dialog'

const preview = {
  targets: [
    { sessionId: 'session-1', engine: 'claude' as const },
    { sessionId: 'session-2', engine: 'codex' as const },
  ],
  stopped: [{ sessionId: 'session-5' }, { sessionId: 'session-6' }],
  excluded: [{ sessionId: 'session-3', reason: 'The process has exited.' }],
  unknown: [{ sessionId: 'session-4', reason: 'No recorded terminal pane.' }],
}

const meta = {
  component: RestartAllDialog,
  args: {
    state: { kind: 'confirm', mode: 'immediate', engine: 'all', preview },
    onCancel: () => undefined,
    onConfirm: () => undefined,
    onEngineChange: () => undefined,
    onUpdateToLatestModelChange: () => undefined,
  },
} satisfies Meta<typeof RestartAllDialog>

export default meta
type Story = StoryObj<typeof meta>

export const ImmediateConfirmation: Story = {
  name: 'The confirmation warns that current work will stop',
}

export const WhenIdleConfirmation: Story = {
  name: 'Each session restarts when its own work becomes idle',
  args: {
    state: { kind: 'confirm', mode: 'whenIdle', engine: 'all', preview },
  },
}

export const NoEligibleSessions: Story = {
  name: 'The confirmation disables restart when no targets are eligible',
  args: {
    state: {
      kind: 'confirm',
      mode: 'immediate',
      engine: 'all',
      preview: {
        targets: [],
        stopped: [],
        excluded: preview.excluded,
        unknown: preview.unknown,
      },
    },
  },
}

export const LatestModel: Story = {
  name: 'The choice moves Claude Code sessions to the latest model',
  args: {
    state: {
      kind: 'confirm',
      mode: 'immediate',
      engine: 'all',
      preview,
      updateToLatestModel: true,
    },
  },
}

export const LatestModelWhenIdle: Story = {
  name: 'Idle restarts use the latest model',
  args: {
    state: {
      kind: 'confirm',
      mode: 'whenIdle',
      engine: 'all',
      preview,
      updateToLatestModel: true,
    },
  },
}

export const LatestModelForCodex: Story = {
  name: 'The latest model choice is unavailable for Codex',
  args: {
    state: {
      kind: 'confirm',
      mode: 'immediate',
      engine: 'codex',
      preview: { ...preview, stopped: [] },
      updateToLatestModel: true,
    },
  },
}

export const OnlyStoppedSessions: Story = {
  name: 'Only stopped sessions can be updated when nothing is running',
  args: {
    state: {
      kind: 'confirm',
      mode: 'immediate',
      engine: 'all',
      preview: { ...preview, targets: [] },
      updateToLatestModel: true,
    },
  },
}

export const OnlyStoppedSessionsOnPhone: Story = {
  ...OnlyStoppedSessions,
  name: 'The phone sheet offers to update the stopped sessions',
  args: { ...OnlyStoppedSessions.args, mobile: true },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const ClaudeCodeFilter: Story = {
  name: 'Only Claude Code sessions are included in the preview',
  args: {
    state: { kind: 'confirm', mode: 'whenIdle', engine: 'claude', preview },
  },
}

export const CodexFilter: Story = {
  name: 'Only Codex sessions are included in the preview',
  args: {
    state: { kind: 'confirm', mode: 'whenIdle', engine: 'codex', preview },
  },
}

export const RefreshingFilteredPreview: Story = {
  name: 'The confirmation stays open while the filtered preview refreshes',
  args: {
    state: {
      kind: 'confirm',
      mode: 'whenIdle',
      engine: 'codex',
      preview: { targets: [], stopped: [], excluded: [], unknown: [] },
      previewLoading: true,
    },
  },
}

export const CheckingTargets: Story = {
  name: 'The dialog shows while target status is checked',
  args: { state: { kind: 'loading-preview', mode: 'immediate' } },
}

export const RequestError: Story = {
  name: 'The dialog explains when the bulk request fails',
  args: {
    state: {
      kind: 'error',
      message: 'The server returned an invalid response.',
    },
  },
}
