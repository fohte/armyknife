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

function getToolRowStates(container: HTMLDivElement) {
  return [...container.querySelectorAll('.chat-tool-operations > li')].map(
    (row) => ({
      tool: row.querySelector('.chat-tool-name')?.textContent ?? null,
      codeCommand: row.getAttribute('data-code-command') ?? null,
    }),
  )
}

function getShellCommandStates(container: HTMLDivElement) {
  return [...container.querySelectorAll('.chat-tool-operations > li')].map(
    (row) => {
      const code = row.querySelector('.chat-tool-shell-code code')
      return {
        lineTexts: [
          ...(code?.querySelectorAll('.chat-tool-shell-line') ?? []),
        ].map((line) => line.textContent),
        commandText: code?.textContent ?? null,
        expandButton: row.querySelector('button')?.textContent ?? null,
      }
    },
  )
}

function getShellCommandLanguageStates(container: HTMLDivElement) {
  return [...container.querySelectorAll('.chat-tool-operations > li')].flatMap(
    (row) => {
      const code = row.querySelector('.chat-tool-shell-code')
      return code === null
        ? []
        : [
            {
              tool: row.querySelector('.chat-tool-name')?.textContent ?? null,
              language: code.getAttribute('data-language'),
              commandText: code.textContent,
            },
          ]
    },
  )
}

function getShellLineGeometry(container: HTMLDivElement) {
  const lines = [
    ...container.querySelectorAll<HTMLElement>('.chat-tool-shell-line'),
  ]
  const firstTop = lines[0]?.getBoundingClientRect().top ?? 0
  return lines.map((line) => {
    const rect = line.getBoundingClientRect()
    return {
      top: Math.round(rect.top - firstTop),
      height: Math.round(rect.height),
    }
  })
}

function getHighlightState(container: HTMLDivElement) {
  const details =
    container.querySelector<HTMLDetailsElement>('.chat-tool-summary')
  const commandCode = container.querySelector('.chat-tool-shell-code code')
  return {
    detailsOpen: details?.open ?? false,
    highlightCalls: vi.mocked(highlightCode).mock.calls.length,
    hasHighlightedTokens:
      (commandCode?.querySelectorAll('span[style]').length ?? 0) > 0,
  }
}

function getPhoneWidthState(container: HTMLDivElement, command: string) {
  const code = container.querySelector<HTMLElement>('.chat-tool-shell-code')
  return {
    commandLength: command.length,
    codeFits: code !== null && code.scrollWidth <= code.clientWidth,
    containerFits: container.scrollWidth <= container.clientWidth,
  }
}

function getPhoneExpansionButtonState(container: HTMLDivElement) {
  const button = container.querySelector<HTMLElement>('.chat-tool-shell-expand')
  return {
    fontSize: button === null ? null : getComputedStyle(button).fontSize,
    minHeight: button === null ? null : getComputedStyle(button).minHeight,
    underlineColor:
      button === null ? null : getComputedStyle(button).textDecorationColor,
  }
}

function getOutputOpenState(
  container: HTMLDivElement,
  button: HTMLButtonElement,
) {
  const region = container.querySelector<HTMLPreElement>(
    '[role="region"][aria-label="Output"]',
  )
  const outputLines =
    region === null
      ? []
      : [...region.querySelectorAll<HTMLElement>('.chat-tool-output-line')]
  const outputLineRects = outputLines.map((line) =>
    line.getBoundingClientRect(),
  )
  return {
    buttonText: button.textContent,
    expanded: button.getAttribute('aria-expanded'),
    output:
      region === null
        ? null
        : outputLines.map((line) => line.textContent).join('\n'),
    maxLineGap: outputLineRects.slice(1).reduce((maximum, rect, index) => {
      const previous = outputLineRects[index]
      return previous === undefined
        ? maximum
        : Math.max(maximum, Math.round(rect.top - previous.bottom))
    }, 0),
    atEnd:
      region !== null &&
      region.scrollTop + region.clientHeight >= region.scrollHeight - 1,
    maxHeight: region === null ? null : getComputedStyle(region).maxHeight,
  }
}

function getOutputClosedState(
  container: HTMLDivElement,
  button: HTMLButtonElement,
) {
  return {
    buttonText: button.textContent,
    expanded: button.getAttribute('aria-expanded'),
    outputHidden:
      container.querySelector<HTMLPreElement>('[aria-label="Output"]')
        ?.hidden ?? null,
  }
}

function getPhoneOutputLayout(container: HTMLDivElement) {
  const details = container.querySelector<HTMLElement>(
    '.chat-tool-failure-details',
  )
  const region = container.querySelector<HTMLElement>('[aria-label="Output"]')
  const row = details?.closest<HTMLElement>('.chat-tool-operations li')
  const status = row?.querySelector<HTMLElement>('.chat-tool-operation-status')
  return {
    outputFillsRow:
      row !== undefined &&
      row !== null &&
      region !== null &&
      Math.round(region.getBoundingClientRect().width) ===
        Math.round(row.getBoundingClientRect().width),
    detailsStayBeforeStatus:
      details !== null &&
      status !== undefined &&
      status !== null &&
      details.getBoundingClientRect().right <=
        status.getBoundingClientRect().left,
    maxHeight: region === null ? null : getComputedStyle(region).maxHeight,
    toggleHeight:
      container
        .querySelector<HTMLElement>('.chat-tool-output-toggle')
        ?.getBoundingClientRect().height ?? null,
  }
}

function getToolNameColumnWidths(container: HTMLDivElement) {
  return [
    ...container.querySelectorAll('.chat-tool-operations .chat-tool-name'),
  ].map((toolName) => toolName.getBoundingClientRect().width)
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

it('recognizes the supported shell command tool names', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Shell ×7 · Read ×1"
        operations={[
          { tool: 'Bash', target: 'echo fixture', failed: false },
          { tool: 'bash', target: 'echo fixture', failed: false },
          { tool: 'exec', target: 'echo fixture', failed: false },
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

  expect(getToolRowStates(container)).toEqual([
    { tool: 'Bash', codeCommand: 'true' },
    { tool: 'bash', codeCommand: 'true' },
    { tool: 'exec', codeCommand: 'true' },
    { tool: 'shell', codeCommand: 'true' },
    { tool: 'Shell', codeCommand: 'true' },
    { tool: 'CommandExecution', codeCommand: 'true' },
    { tool: 'commandExecution', codeCommand: 'true' },
    { tool: 'Read', codeCommand: null },
  ])
})

it('opens the failed output at its end and closes it from the same button', async () => {
  const output = Array.from(
    { length: 40 },
    (_, index) => `fixture line ${String(index + 1)}`,
  ).join('\n')
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1 · 1 failed"
        operations={[
          {
            tool: 'Bash',
            failed: true,
            failure: {
              type: 'failed',
              title: 'Failed',
              reason: 'fixture command reported an error',
              output,
            },
          },
        ]}
        open
      />,
    )
  })

  const button = container.querySelector<HTMLButtonElement>(
    '.chat-tool-output-toggle',
  )
  if (button === null) throw new Error('Expected an output toggle')

  await act(async () => userEvent.click(button))

  expect(getOutputOpenState(container, button)).toEqual({
    buttonText: 'Hide output',
    expanded: 'true',
    output,
    maxLineGap: 0,
    atEnd: true,
    maxHeight: '320px',
  })

  await act(async () => userEvent.click(button))

  expect(getOutputClosedState(container, button)).toEqual({
    buttonText: 'Show output',
    expanded: 'false',
    outputHidden: true,
  })
})

it('uses the phone output height and full row width', () => {
  container.className = 'conversation-pane'
  container.dataset['mobile'] = 'true'
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Read ×1 · 1 failed"
        operations={[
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
        ]}
        open
        openOutput
      />,
    )
  })

  expect(getPhoneOutputLayout(container)).toEqual({
    outputFillsRow: true,
    detailsStayBeforeStatus: true,
    maxHeight: '280px',
    toggleHeight: 44,
  })
})

it('keeps exec input intact and uses JavaScript highlighting for it', () => {
  const execInput = 'const result = await run({cmd: "build preview"})'
  const bashInput = 'printf "fixture output"'
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Shell ×7"
        operations={[
          { tool: 'Bash', target: bashInput, failed: false },
          { tool: 'bash', target: bashInput, failed: false },
          { tool: 'exec', target: execInput, failed: false },
          { tool: 'shell', target: bashInput, failed: false },
          { tool: 'Shell', target: bashInput, failed: false },
          { tool: 'CommandExecution', target: bashInput, failed: false },
          { tool: 'commandExecution', target: bashInput, failed: false },
        ]}
        open
      />,
    )
  })

  expect(getShellCommandLanguageStates(container)).toEqual([
    { tool: 'Bash', language: 'bash', commandText: bashInput },
    { tool: 'bash', language: 'bash', commandText: bashInput },
    { tool: 'exec', language: 'javascript', commandText: execInput },
    { tool: 'shell', language: 'bash', commandText: bashInput },
    { tool: 'Shell', language: 'bash', commandText: bashInput },
    { tool: 'CommandExecution', language: 'bash', commandText: bashInput },
    { tool: 'commandExecution', language: 'bash', commandText: bashInput },
  ])
})

it('uses a 56 pixel tool name column for shell and file rows', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1 · Read ×1"
        operations={[
          { tool: 'Bash', target: 'echo fixture', failed: false },
          { tool: 'Read', target: 'fixture/source.rs', failed: false },
        ]}
        open
      />,
    )
  })

  expect(getToolNameColumnWidths(container)).toEqual([56, 56])
})

it('shows eight lines and expands a nine line shell command', async () => {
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
        summary="Bash ×1 · exec ×1"
        operations={[
          { tool: 'Bash', target: eightLines, failed: false },
          { tool: 'exec', target: nineLines, failed: false },
        ]}
        open
      />,
    )
  })

  expect(getShellCommandStates(container)).toEqual([
    {
      lineTexts: eightLines.split('\n'),
      commandText: eightLines,
      expandButton: null,
    },
    {
      lineTexts: eightLines.split('\n'),
      commandText: eightLines,
      expandButton: 'Show all 9 lines',
    },
  ])

  const expandButton = container.querySelector(
    '.chat-tool-operations li:nth-child(2) button',
  )
  if (!expandButton) throw new Error('Expected the nine line expansion button')
  await act(async () => userEvent.click(expandButton))

  expect(getShellCommandStates(container)).toEqual([
    {
      lineTexts: eightLines.split('\n'),
      commandText: eightLines,
      expandButton: null,
    },
    {
      lineTexts: nineLines.split('\n'),
      commandText: nineLines,
      expandButton: null,
    },
  ])
})

it('keeps an empty eighth line in the collapsed command preview', () => {
  const commandLines = [
    'line 1',
    'line 2',
    'line 3',
    'line 4',
    'line 5',
    'line 6',
    'line 7',
    '',
    'line 9',
  ]
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1"
        operations={[
          { tool: 'Bash', target: commandLines.join('\n'), failed: false },
        ]}
        open
      />,
    )
  })

  expect(getShellCommandStates(container)).toEqual([
    {
      lineTexts: commandLines.slice(0, 8),
      commandText: commandLines.slice(0, 8).join('\n'),
      expandButton: 'Show all 9 lines',
    },
  ])
})

it('preserves a final newline without rendering an extra command line', async () => {
  const nineLines = Array.from(
    { length: 9 },
    (_, index) => `line ${String(index + 1)}`,
  ).join('\n')
  const command = `${nineLines}\n`
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="exec ×1"
        operations={[{ tool: 'exec', target: command, failed: false }]}
        open
      />,
    )
  })

  expect(getShellCommandStates(container)).toEqual([
    {
      lineTexts: nineLines.split('\n').slice(0, 8),
      commandText: nineLines.split('\n').slice(0, 8).join('\n'),
      expandButton: 'Show all 9 lines',
    },
  ])

  const expandButton = container.querySelector(
    '.chat-tool-operations li button',
  )
  if (!expandButton) throw new Error('Expected the command expansion button')
  await act(async () => userEvent.click(expandButton))

  expect(getShellCommandStates(container)).toEqual([
    {
      lineTexts: nineLines.split('\n'),
      commandText: command,
      expandButton: null,
    },
  ])
})

it('does not highlight a closed shell command and highlights it when opened', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1"
        operations={[{ tool: 'Bash', target: 'echo fixture', failed: false }]}
      />,
    )
  })

  await act(async () => {
    await import('#components/syntax-highlighter')
    await Promise.resolve()
  })
  expect(getHighlightState(container)).toEqual({
    detailsOpen: false,
    highlightCalls: 0,
    hasHighlightedTokens: false,
  })

  const summary = container.querySelector('.chat-tool-summary > summary')
  if (!summary) throw new Error('Expected the tool summary toggle')
  await act(async () => userEvent.click(summary))
  await vi.waitFor(() => {
    const highlightState = getHighlightState(container)
    if (
      highlightState.highlightCalls === 0 ||
      !highlightState.hasHighlightedTokens
    ) {
      throw new Error('Expected highlighted shell tokens')
    }
  })
  expect(getHighlightState(container)).toEqual({
    detailsOpen: true,
    highlightCalls: 1,
    hasHighlightedTokens: true,
  })
})

it('highlights each line of an expanded multi line command without losing blank lines', async () => {
  const commandLines = [
    'printf "first fixture line"',
    '',
    'printf "third fixture line"',
    'printf "fourth fixture line"',
    'printf "fifth fixture line"',
    'printf "sixth fixture line"',
    'printf "seventh fixture line"',
    'printf "eighth fixture line"',
    'printf "ninth fixture line"',
  ]
  const command = `${commandLines.join('\n')}\n`
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1"
        operations={[{ tool: 'Bash', target: command, failed: false }]}
        open
      />,
    )
  })

  await vi.waitFor(() => {
    const state = getShellCommandStates(container)[0]
    if (state?.lineTexts[0] === undefined) {
      throw new Error('Expected the initial command lines')
    }
    if (!container.querySelector('.chat-tool-shell-code span[style]')) {
      throw new Error('Expected highlighted command tokens')
    }
  })

  expect(getShellCommandStates(container)).toEqual([
    {
      lineTexts: commandLines.slice(0, 8),
      commandText: commandLines.slice(0, 8).join('\n'),
      expandButton: 'Show all 9 lines',
    },
  ])

  const expandButton = container.querySelector(
    '.chat-tool-operations li button',
  )
  if (!expandButton) throw new Error('Expected the command expansion button')
  await act(async () => userEvent.click(expandButton))
  await vi.waitFor(() => {
    if (vi.mocked(highlightCode).mock.calls.length < 2) {
      throw new Error('Expected the expanded command to be highlighted')
    }
    if (!container.querySelector('.chat-tool-shell-code span[style]')) {
      throw new Error('Expected highlighted expanded command tokens')
    }
  })

  expect(getShellCommandStates(container)).toEqual([
    {
      lineTexts: commandLines,
      commandText: command,
      expandButton: null,
    },
  ])
})

it('keeps highlighted command rows 19 pixels apart including blank lines', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1"
        operations={[
          {
            tool: 'Bash',
            target: [
              'printf "first fixture line"',
              '',
              'printf "third fixture line"',
            ].join('\n'),
            failed: false,
          },
        ]}
        open
      />,
    )
  })

  await vi.waitFor(() => {
    if (!container.querySelector('.chat-tool-shell-code span[style]')) {
      throw new Error('Expected highlighted command tokens')
    }
  })

  expect(getShellLineGeometry(container)).toEqual([
    { top: 0, height: 19 },
    { top: 19, height: 19 },
    { top: 38, height: 19 },
  ])
})

it('wraps a 300 character shell line at phone width', () => {
  container.className = 'conversation-pane'
  container.dataset['mobile'] = 'true'
  container.style.width = '390px'
  const command = 'x'.repeat(300)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1"
        operations={[{ tool: 'Bash', target: command, failed: false }]}
        open
      />,
    )
  })

  expect(getPhoneWidthState(container, command)).toEqual({
    commandLength: 300,
    codeFits: true,
    containerFits: true,
  })
})

it('styles the phone expansion button with the design size and underline', () => {
  container.className = 'conversation-pane'
  container.dataset['mobile'] = 'true'
  container.style.width = '390px'
  const command = Array.from(
    { length: 9 },
    (_, index) => `line ${String(index + 1)}`,
  ).join('\n')
  root = createRoot(container)
  act(() => {
    root?.render(
      <ToolSummary
        summary="Bash ×1"
        operations={[{ tool: 'Bash', target: command, failed: false }]}
        open
      />,
    )
  })

  expect(getPhoneExpansionButtonState(container)).toEqual({
    fontSize: '13px',
    minHeight: '44px',
    underlineColor: 'rgb(82, 82, 91)',
  })
})
