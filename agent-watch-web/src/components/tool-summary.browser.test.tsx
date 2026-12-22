import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { highlightCode } from '#components/syntax-highlighter'
import { ToolSummary } from '#components/tool-summary'

vi.mock('#components/syntax-highlighter', async (importOriginal) => {
  const original =
    await importOriginal<typeof import('#components/syntax-highlighter')>()
  return {
    ...original,
    highlightCode: vi.fn(original.highlightCode),
  }
})

let container: HTMLDivElement
let root: Root | null = null

function getThoughtRowState(
  container: HTMLDivElement,
  thoughtDetails: HTMLDetailsElement,
) {
  const outerSummary = container.querySelector('.chat-tool-summary-text')
  const label = thoughtDetails.querySelector('.chat-tool-name')
  const length = thoughtDetails.querySelector('.chat-tool-thought-length')
  const preview = thoughtDetails.querySelector('.chat-tool-thought-preview')
  const fullText = thoughtDetails.querySelector('.chat-tool-thought-full')

  return {
    width: container.getBoundingClientRect().width,
    groupHeading: outerSummary?.textContent ?? null,
    thoughtOpen: thoughtDetails.open,
    label: label?.textContent ?? null,
    labelFits: label !== null && label.scrollWidth <= label.clientWidth,
    characterCount: length?.textContent ?? null,
    characterCountDisplay:
      length === null ? null : getComputedStyle(length).display,
    previewDisplay: preview === null ? null : getComputedStyle(preview).display,
    fullText: fullText?.textContent ?? null,
    fullTextDisplay:
      fullText === null ? null : getComputedStyle(fullText).display,
  }
}

function getShellExpansionState(
  rows: Element[],
  nineLineCode: Element,
  initial: ReturnType<typeof getInitialShellState>,
) {
  return {
    initial,
    expanded: {
      lineCount: nineLineCode.querySelectorAll('.chat-tool-shell-line').length,
      button: rows[1]?.querySelector('button')?.textContent ?? null,
      commandText: nineLineCode.textContent,
    },
  }
}

function getInitialShellState(
  rows: Element[],
  eightLineCode: Element,
  nineLineCode: Element,
  expandButton: HTMLButtonElement,
  trailingLineButton: HTMLButtonElement,
  trailingLineCode: Element,
) {
  return {
    shellRows: rows.map(
      (row) => row.getAttribute('data-shell-command') ?? null,
    ),
    nameColumnWidths: rows.map(
      (row) =>
        row.querySelector('.chat-tool-name')?.getBoundingClientRect().width,
    ),
    eightLineCount: eightLineCode.querySelectorAll('.chat-tool-shell-line')
      .length,
    eightLineButton: rows[0]?.querySelector('button')?.textContent ?? null,
    nineLineCount: nineLineCode.querySelectorAll('.chat-tool-shell-line')
      .length,
    nineLineButton: expandButton.textContent,
    trailingLineButton: trailingLineButton.textContent,
    trailingLineText: trailingLineCode.textContent,
    eightLineText: eightLineCode.textContent,
  }
}

function getPhoneShellState(
  container: HTMLDivElement,
  code: HTMLElement,
  commandCode: Element,
  command: string,
  closedState: { highlightedTokens: number; commandText: string | null },
  closedHighlightCalls: number,
) {
  return {
    closedState,
    closedHighlightCalls,
    openState: {
      highlightedTokens: commandCode.querySelectorAll('span[style]').length > 0,
      highlightCalls: vi.mocked(highlightCode).mock.calls.length,
      commandText: commandCode.textContent,
      codeFits: code.scrollWidth <= code.clientWidth,
      containerFits: container.scrollWidth <= container.clientWidth,
      readRow:
        container.querySelector('.chat-tool-target')?.textContent ?? null,
    },
    commandLength: command.length,
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.mocked(highlightCode).mockClear()
  container = document.createElement('div')
  container.style.width = '320px'
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows an expanded thought once and keeps its label visible at mobile width', async () => {
  const thoughtText = 'Review 👩‍💻.'
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Thought ×1 · Read ×1"
        operations={[]}
        items={[
          { type: 'thinking', text: thoughtText },
          {
            type: 'tool_use',
            tool: 'Read',
            target: 'fixture/source.rs',
            failed: false,
          },
        ]}
        open
      />,
    )
  })

  const thoughtDetails = container.querySelector<HTMLDetailsElement>(
    '.chat-tool-thought details',
  )
  const thoughtSummary = thoughtDetails?.querySelector('summary') ?? null
  if (thoughtDetails === null || thoughtSummary === null) {
    throw new Error('Expected the grouped thought row')
  }

  await act(async () => userEvent.click(thoughtSummary))

  expect(getThoughtRowState(container, thoughtDetails)).toEqual({
    width: 320,
    groupHeading: '1 thought · 1 tool call',
    thoughtOpen: true,
    label: 'Thought',
    labelFits: true,
    characterCount: '9 chars',
    characterCountDisplay: 'block',
    previewDisplay: 'none',
    fullText: thoughtText,
    fullTextDisplay: 'block',
  })
})

it('expands only shell commands and preserves the eight line limit', async () => {
  const eightLines = Array.from(
    { length: 8 },
    (_, index) => `line ${String(index + 1)}`,
  ).join('\n')
  const nineLines = Array.from(
    { length: 9 },
    (_, index) => `line ${String(index + 1)}`,
  ).join('\n')
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="9 tool calls"
        operations={[
          { tool: 'Bash', target: eightLines, failed: false },
          { tool: 'bash', target: nineLines, failed: false },
          { tool: 'exec', target: `${nineLines}\n`, failed: false },
          { tool: 'shell', target: 'echo fixture', failed: false },
          { tool: 'Shell', target: 'echo fixture', failed: false },
          { tool: 'CommandExecution', target: 'echo fixture', failed: false },
          { tool: 'commandExecution', target: 'echo fixture', failed: false },
          { tool: 'Read', target: 'fixture/source.rs', failed: false },
        ]}
        open
      />,
    )
  })

  const rows = [...container.querySelectorAll('.chat-tool-operations > li')]
  const eightLineCode = rows[0]?.querySelector('code')
  const nineLineCode = rows[1]?.querySelector('code')
  const expandButton = rows[1]?.querySelector('button')
  const trailingLineButton = rows[2]?.querySelector('button')
  const trailingLineCode = rows[2]?.querySelector('code')
  if (
    !eightLineCode ||
    !nineLineCode ||
    !expandButton ||
    !trailingLineButton ||
    !trailingLineCode
  ) {
    throw new Error('Expected the shell command rows')
  }

  const initial = getInitialShellState(
    rows,
    eightLineCode,
    nineLineCode,
    expandButton,
    trailingLineButton,
    trailingLineCode,
  )

  await act(async () => userEvent.click(expandButton))

  const expected = {
    initial: {
      shellRows: ['true', 'true', 'true', 'true', 'true', 'true', 'true', null],
      nameColumnWidths: [56, 56, 56, 56, 56, 56, 56, 56],
      eightLineCount: 8,
      eightLineButton: null,
      nineLineCount: 8,
      nineLineButton: 'Show all 9 lines',
      trailingLineButton: 'Show all 9 lines',
      trailingLineText: eightLines,
      eightLineText: eightLines,
    },
    expanded: {
      lineCount: 9,
      button: null,
      commandText: nineLines,
    },
  }
  expect(getShellExpansionState(rows, nineLineCode, initial)).toEqual(expected)
})

it('highlights open shell commands and wraps an unbroken line on a phone', async () => {
  container.className = 'conversation-pane'
  container.dataset.mobile = 'true'
  container.style.width = '390px'
  const command = 'x'.repeat(300)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1 · Read ×1"
        operations={[
          { tool: 'Bash', target: command, failed: false },
          { tool: 'Read', target: 'fixture/source.rs', failed: false },
        ]}
      />,
    )
  })

  const summary = container.querySelector('.chat-tool-summary > summary')
  const code = container.querySelector<HTMLElement>('.chat-tool-shell-code')
  const commandCode = code?.querySelector('code')
  if (!summary || !code || !commandCode) {
    throw new Error('Expected the collapsed shell command row')
  }
  const closedState = {
    highlightedTokens: commandCode.querySelectorAll('span[style]').length,
    commandText: commandCode.textContent,
  }
  await act(async () => {
    await import('#components/syntax-highlighter')
    await Promise.resolve()
  })

  const closedHighlightCalls = vi.mocked(highlightCode).mock.calls.length
  await act(async () => userEvent.click(summary))
  await vi.waitFor(() => {
    if (
      commandCode.querySelectorAll('span[style]').length === 0 ||
      vi.mocked(highlightCode).mock.calls.length === 0
    ) {
      throw new Error('Expected highlighted shell tokens')
    }
  })

  const expected = {
    closedState: { highlightedTokens: 0, commandText: command },
    closedHighlightCalls: 0,
    openState: {
      highlightedTokens: true,
      highlightCalls: 1,
      commandText: command,
      codeFits: true,
      containerFits: true,
      readRow: 'fixture/source.rs',
    },
    commandLength: 300,
  }
  expect(
    getPhoneShellState(
      container,
      code,
      commandCode,
      command,
      closedState,
      closedHighlightCalls,
    ),
  ).toEqual(expected)
})
