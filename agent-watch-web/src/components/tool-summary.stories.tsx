import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { clockAt } from '#components/resting-clock-fixtures.test'
import { ToolSummary } from '#components/tool-summary'
import type { ToolGroupItem } from '#types'

const at = (hours: number, minutes: number) =>
  new Date(2030, 4, 2, hours, minutes).toISOString()

const restedFor = (
  state: 'completed' | 'interrupted',
  since: string,
  endedAt: string,
): ToolGroupItem => ({ type: 'rest', state, since, endedAt })

const restingNow: ToolGroupItem = {
  type: 'rest',
  state: 'resting',
  since: at(14, 2),
  until: at(14, 32),
}

const cutOffRest: ToolGroupItem = {
  type: 'rest',
  state: 'cut_off',
  since: at(14, 2),
}

const editCall: ToolGroupItem = {
  type: 'tool_use',
  tool: 'Edit',
  target: 'package.json',
  failed: false,
}

const shellCall: ToolGroupItem = {
  type: 'tool_use',
  tool: 'Shell',
  target: 'gh run view --json status',
  failed: false,
}

const conversationWidthDecorator: Decorator = (Story) => (
  <div
    style={{
      boxSizing: 'border-box',
      display: 'flex',
      width: 'min(100%, 600px)',
      minWidth: 0,
      maxWidth: '600px',
      height: '400px',
      flex: 'none',
      flexDirection: 'column',
      gap: '14px',
      overflowY: 'auto',
      padding: '24px',
    }}
  >
    <Story />
  </div>
)

const phoneWidthDecorator: Decorator = (Story) => (
  <div
    className="conversation-pane"
    data-mobile="true"
    style={{ boxSizing: 'border-box', width: 'min(100%, 390px)' }}
  >
    <Story />
  </div>
)

const meta = {
  component: ToolSummary,
  args: {
    summary: 'Edit sample.rs  Read ×1  exec ×1  Agent ×1',
    operations: [
      { tool: 'Read', target: 'src/sample.rs', failed: false },
      {
        tool: 'exec',
        target: 'const result = await run({cmd: "build preview"})',
        failed: false,
      },
      {
        tool: 'Agent',
        target: 'Explore · Find fixture loaders',
        failed: false,
      },
      { tool: 'Edit', target: 'src/sample.rs', failed: false },
    ],
    open: false,
  },
} satisfies Meta<typeof ToolSummary>

export default meta
type Story = StoryObj<typeof meta>

const longFailureReason =
  'The fixture command could not complete because its generated input omitted a required reference value and every retry returned the same validation failure.'

export const CollapsedSummaryShowsActivity: Story = {
  name: 'the collapsed summary shows activity text and a chevron',
}

export const ExpandedSummaryShowsToolTargets: Story = {
  name: 'the expanded summary shows each tool and its target',
  args: { open: true },
}

export const ExecInputUsesJavaScriptHighlighting: Story = {
  name: 'the exec input stays intact with JavaScript syntax highlighting',
  args: {
    summary: 'exec ×1',
    operations: [
      {
        tool: 'exec',
        target: 'const result = await run({cmd: "build preview"})',
        failed: false,
      },
    ],
    open: true,
  },
}

export const FailedSummaryHighlightsFailures: Story = {
  name: 'the failed operation is highlighted in red',
  args: {
    summary: '3 actions · 1 failed',
    operations: [
      { tool: 'Read', target: 'src/sample.rs', failed: false },
      { tool: 'Edit', target: 'src/sample.rs', failed: false },
      { tool: 'Bash', target: 'echo fictional failure', failed: true },
    ],
  },
}

export const FailedToolShowsItsReason: Story = {
  name: 'the failed tool shows its exit code and reason',
  args: {
    summary: 'Bash ×1 · 1 failed',
    operations: [
      {
        tool: 'Bash',
        target: 'echo fixture',
        failed: true,
        failure: {
          type: 'failed',
          title: 'Exit 3',
          reason: 'fixture command reported an error',
          output: 'Exit code 3\nfixture command reported an error',
        },
      },
    ],
    open: true,
  },
}

export const LongFailedToolReasonWrapsAfterTitle: Story = {
  name: 'a long failure reason wraps after its title on desktop',
  decorators: [conversationWidthDecorator],
  args: {
    summary: 'Bash ×1 · 1 failed',
    operations: [
      {
        tool: 'Bash',
        target: 'fixture command',
        failed: true,
        failure: {
          type: 'failed',
          title: 'Exit 1',
          reason: longFailureReason,
        },
      },
    ],
    open: true,
  },
}

export const FailedToolOutputIsOpen: Story = {
  name: 'the failed tool output is open below its reason',
  args: {
    summary: 'Bash ×1 · 1 failed',
    operations: [
      {
        tool: 'Bash',
        target: 'echo fixture',
        failed: true,
        failure: {
          type: 'failed',
          title: 'Exit 3',
          reason: 'fixture command reported an error',
          output: 'Exit code 3\nfixture command reported an error',
        },
      },
    ],
    open: true,
    openOutput: true,
  },
}

export const DeniedToolShowsItsReason: Story = {
  name: 'the denied tool shows its hook reason',
  args: {
    summary: 'Bash ×1 · 1 failed',
    operations: [
      {
        tool: 'Bash',
        target: 'echo fixture',
        failed: true,
        failure: {
          type: 'denied',
          title: 'Denied by hook',
          reason: 'fixture permission rule blocked the command',
        },
      },
    ],
    open: true,
  },
}

export const TimedOutToolShowsItsReason: Story = {
  name: 'the timed out tool shows its timeout and output action',
  args: {
    summary: 'Read ×1 · 1 failed',
    operations: [
      {
        tool: 'Read',
        failed: true,
        failure: {
          type: 'failed',
          title: 'Timed out',
          reason: 'after 30 seconds',
          output: 'Command timed out after 30 seconds',
        },
      },
    ],
    open: true,
  },
}

export const DesktopFailedToolOutputIsOpen: Story = {
  name: 'the desktop output opens in a scrollable frame at the latest lines',
  decorators: [conversationWidthDecorator],
  args: {
    summary: 'Bash ×1 · 1 failed',
    operations: [
      {
        tool: 'Bash',
        failed: true,
        failure: {
          type: 'failed',
          title: 'Exit 1',
          reason: 'fixture command reported an error',
          output: Array.from(
            { length: 36 },
            (_, line) => `fixture output line ${String(line + 1)}`,
          ).join('\n'),
        },
      },
    ],
    open: true,
    openOutput: true,
  },
}

export const PhoneFailedToolOutputIsOpen: Story = {
  name: 'the phone shows the full width output panel',
  decorators: [phoneWidthDecorator],
  args: {
    summary: 'Bash ×1 · 1 failed',
    operations: [
      {
        tool: 'Bash',
        failed: true,
        failure: {
          type: 'failed',
          title: 'Timed out',
          reason: 'after 30 seconds',
          output: 'Command timed out after 30 seconds',
        },
      },
    ],
    open: true,
    openOutput: true,
  },
}

export const PhoneDeniedToolShowsItsReason: Story = {
  name: 'the phone shows the denied reason below an empty target',
  decorators: [phoneWidthDecorator],
  args: {
    summary: 'Read ×1 · 1 failed',
    operations: [
      {
        tool: 'Read',
        failed: true,
        failure: {
          type: 'denied',
          title: 'Denied by you',
          reason: 'fixture request was declined',
        },
      },
    ],
    open: true,
  },
}

export const PhoneLongFailedToolReasonWrapsAfterTitle: Story = {
  name: 'a long failure reason wraps after its title on a phone',
  decorators: [phoneWidthDecorator],
  args: {
    summary: 'Read ×1 · 1 failed',
    operations: [
      {
        tool: 'Read',
        failed: true,
        failure: {
          type: 'failed',
          title: 'Failed',
          reason: longFailureReason,
        },
      },
    ],
    open: true,
  },
}

export const ExpandedOperationsOmitEmptyTargets: Story = {
  name: 'the expanded summary omits empty targets',
  args: {
    summary: '2 actions',
    operations: [
      { tool: 'Read', target: null, failed: false },
      { tool: 'Edit', target: '', failed: false },
    ],
    open: true,
  },
}

export const LongOperationPathFitsConversation: Story = {
  name: 'An expanded summary keeps a long operation path inside the conversation',
  args: {
    open: true,
    operations: [
      {
        tool: 'Read',
        target:
          'sample/workspace/verification/runs/retry-policy/output/collected/responses/fixtures/request-timing-summary.json',
        failed: false,
      },
    ],
  },
  decorators: [conversationWidthDecorator],
}

export const LongCollapsedOperationPathFitsConversation: Story = {
  name: 'A collapsed summary truncates a long operation path inside the conversation',
  args: {
    summary:
      'Read sample/workspace/verification/runs/retry-policy/output/collected/responses/fixtures/request-timing-summary.json',
    operations: [
      {
        tool: 'Read',
        target:
          'sample/workspace/verification/runs/retry-policy/output/collected/responses/fixtures/request-timing-summary.json',
        failed: false,
      },
    ],
  },
  decorators: [conversationWidthDecorator],
}

export const ThoughtCountAppearsInTheCollapsedSummary: Story = {
  name: 'The collapsed summary counts thoughts alongside tool activity',
  args: {
    summary: 'Thought ×2 · Edit sample.rs · Read ×1',
    operations: [
      { tool: 'Edit', target: 'src/sample.rs', failed: false },
      { tool: 'Read', target: 'src/sample.rs', failed: false },
    ],
    items: [
      { type: 'thinking', text: 'Review the first fictional requirement.' },
      {
        type: 'tool_use',
        tool: 'Edit',
        target: 'src/sample.rs',
        failed: false,
      },
      { type: 'thinking', text: 'Check the second fictional requirement.' },
      {
        type: 'tool_use',
        tool: 'Read',
        target: 'src/sample.rs',
        failed: false,
      },
    ],
  },
}

export const ExpandedThoughtRowsShowCharacterCounts: Story = {
  name: 'The expanded thought rows show character counts with tool calls',
  args: {
    summary: 'Thought ×2 · Edit sample.rs · Read ×1',
    operations: [
      { tool: 'Edit', target: 'src/sample.rs', failed: false },
      { tool: 'Read', target: 'src/sample.rs', failed: false },
    ],
    items: [
      { type: 'thinking', text: 'Review the first fictional requirement.' },
      {
        type: 'tool_use',
        tool: 'Edit',
        target: 'src/sample.rs',
        failed: false,
      },
      { type: 'thinking', text: 'Check the second fictional requirement.' },
      {
        type: 'tool_use',
        tool: 'Read',
        target: 'src/sample.rs',
        failed: false,
      },
    ],
    open: true,
    openThoughts: true,
  },
}

export const ThinkingWithoutToolsFormsItsOwnSummary: Story = {
  name: 'Thoughts without tool calls form an expandable summary',
  args: {
    summary: 'Thought ×2',
    operations: [],
    items: [
      { type: 'thinking', text: 'Review the first fictional requirement.' },
      { type: 'thinking', text: 'Check the second fictional requirement.' },
    ],
  },
  decorators: [conversationWidthDecorator],
}

export const EightShellLinesNeedNoExpansion: Story = {
  name: 'eight shell lines appear without an expansion button',
  args: {
    open: true,
    operations: [
      {
        tool: 'Bash',
        target: [
          'printf "first fixture line"',
          'printf "second fixture line"',
          'printf "third fixture line"',
          'printf "fourth fixture line"',
          'printf "fifth fixture line"',
          'printf "sixth fixture line"',
          'printf "seventh fixture line"',
          'printf "eighth fixture line"',
        ].join('\n'),
        failed: false,
      },
    ],
  },
}

const nineLineShellCommand = [
  'printf "first fixture line"',
  'printf "second fixture line"',
  'printf "third fixture line"',
  'printf "fourth fixture line"',
  'printf "fifth fixture line"',
  'printf "sixth fixture line"',
  'printf "seventh fixture line"',
  'printf "eighth fixture line"',
  'printf "ninth fixture line"',
].join('\n')

export const NineShellLinesCanExpand: Story = {
  name: 'nine shell lines show the first eight and an expansion button',
  args: {
    open: true,
    operations: [
      {
        tool: 'CommandExecution',
        target: nineLineShellCommand,
        failed: false,
      },
    ],
  },
}

export const NineShellLinesCanExpandOnPhone: Story = {
  name: 'nine shell lines show a touch sized expansion button on a phone',
  args: {
    open: true,
    operations: [
      {
        tool: 'Bash',
        target: nineLineShellCommand,
        failed: false,
      },
    ],
  },
  decorators: [phoneWidthDecorator],
}

export const ExpandedNineShellLines: Story = {
  name: 'all nine shell lines are visible after expansion',
  args: {
    open: true,
    showAllCommandLines: true,
    operations: [
      {
        tool: 'CommandExecution',
        target: nineLineShellCommand,
        failed: false,
      },
    ],
  },
}

export const LongShellLineWrapsOnPhone: Story = {
  name: 'a long shell line wraps inside a phone sized conversation',
  args: {
    open: true,
    operations: [{ tool: 'bash', target: 'x'.repeat(300), failed: false }],
  },
  decorators: [phoneWidthDecorator],
}

export const ShellAndFileRowsStayAligned: Story = {
  name: 'shell and file rows share the same tool name column',
  args: {
    open: true,
    operations: [
      {
        tool: 'Bash',
        target: "printf '%s\\n' 'fixture output' | sort",
        failed: false,
      },
      { tool: 'Read', target: 'fixture/source.rs', failed: false },
    ],
  },
}

export const ThoughtRowsUseTouchSizedTargetsOnIPhone: Story = {
  name: 'Expanded thought rows use touch sized targets on an iPhone',
  args: {
    summary: 'Thought ×1 · Read ×1',
    operations: [{ tool: 'Read', target: 'src/example.ts', failed: false }],
    items: [
      { type: 'thinking', text: 'Review the fictional requirement.' },
      {
        type: 'tool_use',
        tool: 'Read',
        target: 'src/example.ts',
        failed: false,
      },
    ],
    open: true,
    openThoughts: true,
  },
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  decorators: [
    (Story) => (
      <div
        className="conversation-pane"
        data-mobile="true"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          height: 844,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const RestingAfterOtherTools: Story = {
  name: 'the closed line leads with the planned end of a rest that is going on',
  beforeEach: clockAt(14, 14),
  args: {
    summary: 'Edit package.json · Shell ×1',
    operations: [],
    items: [editCall, shellCall, restingNow],
    isTurnRunning: true,
  },
}

export const OpenedWhileResting: Story = {
  name: 'the opened list marks the rest that is going on with a grey hourglass',
  beforeEach: clockAt(14, 14),
  args: { ...RestingAfterOtherTools.args, open: true },
}

export const OpenedWhileRestingWithoutTools: Story = {
  name: 'the heading of a rest without other tools has no count',
  beforeEach: clockAt(14, 14),
  args: {
    summary: '',
    operations: [],
    items: [restingNow],
    isTurnRunning: true,
    open: true,
  },
}

export const ResumedEarlyByAMessage: Story = {
  name: 'a rest a message ended early shows how long it really rested',
  beforeEach: clockAt(15, 0),
  args: {
    summary: 'Edit package.json · Shell ×1',
    operations: [],
    items: [restedFor('completed', at(14, 2), at(14, 14)), editCall, shellCall],
    open: true,
  },
}

export const RestedTwiceShowsTheTotal: Story = {
  name: 'the closed line adds up the lengths of two rests',
  beforeEach: clockAt(15, 0),
  args: {
    summary: 'Shell ×2',
    operations: [],
    items: [
      restedFor('completed', at(13, 0), at(13, 30)),
      shellCall,
      restedFor('completed', at(13, 31), at(14, 16)),
      shellCall,
    ],
  },
}

export const OpenedAfterTwoRests: Story = {
  name: 'the opened list gives each of two rests its own row',
  beforeEach: clockAt(15, 0),
  args: { ...RestedTwiceShowsTheTotal.args, open: true },
}

export const RestInterrupted: Story = {
  name: 'an interrupted rest has a grey mark and its real length',
  beforeEach: clockAt(15, 0),
  args: {
    summary: 'Shell ×1',
    operations: [],
    items: [shellCall, restedFor('interrupted', at(14, 2), at(14, 14))],
    open: true,
  },
}

export const RestCutOff: Story = {
  name: 'the closed line says that a rest was cut off',
  beforeEach: clockAt(15, 0),
  args: {
    summary: 'Shell ×1',
    operations: [],
    items: [shellCall, cutOffRest],
  },
}

export const OpenedRestCutOff: Story = {
  name: 'a cut off rest shows its start and an unknown end',
  beforeEach: clockAt(15, 0),
  args: { ...RestCutOff.args, open: true },
}

export const RestOnPhone: Story = {
  name: 'the phone shows the same rest rows',
  beforeEach: clockAt(15, 0),
  args: OpenedAfterTwoRests.args ?? {},
  decorators: [phoneWidthDecorator],
}
