import type { Meta, StoryObj } from '@storybook/react-vite'

import { RestartAllDialog } from '#components/restart-all-dialog'
import type { RestartAllDialogState } from '#restart-all-types'

const preview = {
  targets: [{ sessionId: 'session-1' }, { sessionId: 'session-2' }],
  excluded: [{ sessionId: 'session-3', reason: 'The process has exited.' }],
  unknown: [{ sessionId: 'session-4', reason: 'No recorded terminal pane.' }],
}

const meta = {
  component: RestartAllDialog,
  args: {
    state: { kind: 'confirm', mode: 'immediate', engine: 'all', preview },
    sessions: [
      { id: 'session-1', title: 'Update the deployment guide' },
      { id: 'session-2', title: 'Review the service migration' },
      { id: 'session-3', title: 'Check the release checklist' },
      { id: 'session-4', title: 'Investigate the worker timeout' },
    ],
    onCancel: () => undefined,
    onConfirm: () => undefined,
    onEngineChange: () => undefined,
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
        excluded: preview.excluded,
        unknown: preview.unknown,
      },
    },
  },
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
      preview: { targets: [], excluded: [], unknown: [] },
      previewLoading: true,
    },
  },
}

export const CheckingTargets: Story = {
  name: 'The dialog shows while target status is checked',
  args: { state: { kind: 'loading-preview', mode: 'immediate' } },
}

export const RestartingSessions: Story = {
  name: 'The dialog shows while sessions are restarting',
  args: {
    state: { kind: 'submitting', mode: 'immediate', engine: 'all', preview },
  },
}

export const CancelingRestarts: Story = {
  name: 'The dialog shows while scheduled restarts are being canceled',
  args: { state: { kind: 'canceling' } },
}

export const RestartResults: Story = {
  name: 'The results show successful, excluded, unknown, and failed sessions',
  args: {
    state: {
      kind: 'restart-result',
      mode: 'immediate',
      preview,
      response: {
        results: [
          { sessionId: 'session-1', outcome: 'restarted' },
          {
            sessionId: 'session-2',
            outcome: 'failed',
            reason: 'Pane is busy.',
          },
        ],
      },
    } satisfies RestartAllDialogState,
  },
}

export const CancellationResults: Story = {
  name: 'The results show canceled restarts and failures',
  args: {
    state: {
      kind: 'cancel-result',
      response: {
        cancelled: ['session-1'],
        failed: [{ sessionId: 'session-2', reason: 'Session is unavailable.' }],
      },
    },
  },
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
