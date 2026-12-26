import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it, vi } from 'vitest'

import { ToolSummary } from '#components/tool-summary'
import type { RestPeriod, ToolGroupItem } from '#types'

vi.mock('#use-page-clock-time', () => ({
  usePageClockTime: () => new Date(2030, 4, 2, 15, 0).getTime(),
}))

const at = (hours: number, minutes: number, seconds = 0) =>
  new Date(2030, 4, 2, hours, minutes, seconds).toISOString()

const resting: RestPeriod = {
  state: 'resting',
  since: at(14, 2),
  until: at(14, 32),
}
const completed = (since: string, endedAt: string): RestPeriod => ({
  state: 'completed',
  since,
  endedAt,
})
const interrupted: RestPeriod = {
  state: 'interrupted',
  since: at(14, 2),
  endedAt: at(14, 14),
}
const cutOff: RestPeriod = { state: 'cut_off', since: at(14, 2) }

const shell: ToolGroupItem = {
  type: 'tool_use',
  tool: 'Shell',
  target: 'gh run view',
  failed: false,
}

const render = (
  rests: readonly RestPeriod[],
  isTurnRunning: boolean,
  { open = false, summary = 'Shell ×1' } = {},
) =>
  renderToStaticMarkup(
    <ToolSummary
      summary={summary}
      operations={[]}
      items={[
        shell,
        ...rests.map((rest) => ({ type: 'rest' as const, ...rest })),
      ]}
      isTurnRunning={isTurnRunning}
      open={open}
    />,
  )

const closedRow = (line: string) =>
  `<summary><span class="chat-tool-summary-text">${line}</span></summary>`

it.each([
  {
    name: 'a rest that is going on',
    rests: [resting],
    isTurnRunning: true,
    line: 'Resting until 14:32 · Shell ×1',
  },
  {
    name: 'a rest with no end after the turn stopped',
    rests: [resting],
    isTurnRunning: false,
    line: 'Rest cut off · Shell ×1',
  },
  {
    name: 'a rest the next turn cut off',
    rests: [completed(at(13, 0), at(13, 30)), cutOff],
    isTurnRunning: true,
    line: 'Rest cut off · Shell ×1',
  },
  {
    name: 'two finished rests',
    rests: [
      completed(at(13, 0), at(13, 30)),
      completed(at(13, 31), at(14, 16)),
    ],
    isTurnRunning: false,
    line: 'Rested 1h 15m · Shell ×1',
  },
  {
    name: 'seconds that add up to a minute',
    rests: [
      completed(at(13, 0), at(13, 0, 40)),
      completed(at(13, 1), at(13, 1, 40)),
    ],
    isTurnRunning: false,
    line: 'Rested 1m · Shell ×1',
  },
  {
    name: 'a rest shorter than a minute',
    rests: [completed(at(13, 0), at(13, 0, 45))],
    isTurnRunning: false,
    line: 'Rested 45s · Shell ×1',
  },
  {
    name: 'a rest the user stopped',
    rests: [interrupted],
    isTurnRunning: false,
    line: 'Rested 12m · Shell ×1',
  },
])('leads the closed line with $name', ({ rests, isTurnRunning, line }) => {
  const summary = render(rests, isTurnRunning).match(/<summary>.*?<\/summary>/)

  expect(summary?.[0]).toBe(closedRow(line))
})

it('shows only the rest on the line of a group without tools', () => {
  const markup = renderToStaticMarkup(
    <ToolSummary
      summary=""
      operations={[]}
      items={[{ type: 'rest', ...resting }]}
      isTurnRunning
    />,
  )

  expect(markup.match(/<summary>.*?<\/summary>/)?.[0]).toBe(
    closedRow('Resting until 14:32'),
  )
})

it('lists each rest where it happened and leaves it out of the count', () => {
  const markup = render(
    [completed(at(14, 2), at(14, 32)), interrupted, cutOff, resting],
    true,
    { open: true },
  ).replace(/<svg[^>]*aria-label="Resting"[^>]*>.*?<\/svg>/, '<hourglass/>')

  const row = (text: string, status: string) =>
    `<li data-has-target="true" data-failed="false"><span class="chat-tool-name">Rest</span><span class="chat-tool-target chat-tool-rest-period">${text}</span>${status}</li>`
  const mark = (label: string, glyph: string) =>
    `<span class="chat-tool-operation-status" role="img" aria-label="${label}">${glyph}</span>`

  expect(markup).toBe(
    [
      '<details class="chat-tool-summary" data-has-operations="true" open="">',
      '<summary><span class="chat-tool-summary-text">Resting until 14:32 · 1 tool call</span><span class="chat-tool-summary-collapse">‹ Collapse</span></summary>',
      '<ul class="chat-tool-operations">',
      '<li data-has-target="true" data-failed="false" data-code-command="true"><span class="chat-tool-name">Shell</span><div class="chat-tool-shell-target"><pre class="syntax-code-block chat-tool-shell-code" data-language="bash"><code class="language-bash"><span class="chat-tool-shell-line">gh run view</span></code></pre></div>',
      mark('Succeeded', '✓'),
      '</li>',
      row('30m · 14:02 to 14:32', mark('Succeeded', '✓')),
      row('12m · 14:02 to 14:14', mark('Interrupted', '⊘')),
      row('started 14:02, end unknown', mark('Cut off', '⊘')),
      row('since 14:02 · until 14:32', '<hourglass/>'),
      '</ul></details>',
    ].join(''),
  )
})
