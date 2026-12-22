import type { Meta, StoryObj } from '@storybook/react-vite'

import type { SessionUsage } from '#agent-usage'
import { SessionUsageRow } from '#components/session-usage-row'
import type { WorkTypeStatus } from '#work-type-api'

const claudeUsage: SessionUsage = {
  sessionId: 'example-claude-session',
  engine: 'claude',
  model: 'Example Model A',
  effort: 'medium',
  context: {
    usedTokens: 12_345,
    windowTokens: 200_000,
    usedPercentage: 7,
  },
  rateLimits: {
    fiveHour: {
      usedPercentage: 23,
      resetsAt: 1_900_000_000,
      windowSeconds: 18_000,
    },
    sevenDay: {
      usedPercentage: 58,
      resetsAt: 1_900_500_000,
      windowSeconds: 604_800,
    },
  },
  version: '0.1.0',
  observedAt: '2030-01-01T00:00:00Z',
}

const codexUsage: SessionUsage = {
  ...claudeUsage,
  sessionId: 'example-codex-session',
  engine: 'codex',
  model: 'Example Model B',
  effort: 'high',
  context: {
    usedTokens: 15_200,
    windowTokens: 272_000,
    usedPercentage: 8,
  },
  rateLimits: {
    fiveHour: null,
    sevenDay: null,
  },
  version: '0.2.0',
}

const appliedRoleStatus: WorkTypeStatus = {
  session_id: 'sample-session',
  engine: 'claude',
  work_type: 'sample-role',
  pinned: true,
  persistent: true,
  current_skill_path:
    '/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
  current_skill_version: 'abcdef0123456789',
  version_in_context: 'abcdef0123456789',
  context_skill_name: 'sample-role',
  injected_at: '2026-12-01T10:42:00.000Z',
  delivery_next_part: null,
  delivery_parts: null,
  error: null,
  status: 'applied',
}

const meta = {
  component: SessionUsageRow,
  args: { usage: claudeUsage },
  decorators: [
    (Story) => (
      <div style={{ width: '880px', background: '#0a0a0a' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionUsageRow>

export default meta
type Story = StoryObj<typeof meta>

export const ClaudeShowsModelContextAndVersion: Story = {
  name: 'Claude Code shows model, context, and version',
}

export const CodexShowsContextAndVersion: Story = {
  name: 'Codex shows context and version',
  args: { usage: codexUsage },
}

export const MissingUsageIsHidden: Story = {
  name: 'The row is hidden when the session has no recorded usage',
  args: { usage: null },
}

export const MobileWrapsTheUsageRow: Story = {
  name: 'The row wraps its values on a narrow screen',
  args: { usage: claudeUsage, isMobile: true },
  decorators: [
    (Story) => (
      <div style={{ width: '360px', background: '#0a0a0a' }}>
        <Story />
      </div>
    ),
  ],
}

export const RolePopoverIsOpen: Story = {
  name: 'The usage row shows the open role popover',
  args: {
    usage: claudeUsage,
    roleOpen: true,
    workTypeStatus: appliedRoleStatus,
    skillModifiedAt: '2026-12-01T10:51:00.000Z',
  },
}
