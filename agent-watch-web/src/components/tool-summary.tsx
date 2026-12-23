import '#components/tool-summary.css'

import {
  Fragment,
  type ReactNode,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react'

import { SyntaxCodeBlock } from '#components/syntax-code-block'
import type { ToolFailure, ToolGroupItem, ToolOperation } from '#types'

type ToolSummaryOperation = Omit<ToolOperation, 'target'> & {
  target?: string | null
}

const fileEditToolNames = new Set([
  'Edit',
  'Write',
  'MultiEdit',
  'NotebookEdit',
  'apply_patch',
  'write_file',
  'edit_file',
  'FileChange',
  'fileChange',
])

const codeToolLanguages = new Map<string, string>([
  ['Bash', 'bash'],
  ['bash', 'bash'],
  ['exec', 'javascript'],
  ['shell', 'bash'],
  ['Shell', 'bash'],
  ['CommandExecution', 'bash'],
  ['commandExecution', 'bash'],
])

type ToolSummaryProps = {
  summary: string
  operations: readonly ToolSummaryOperation[]
  items?: readonly ToolGroupItem[]
  children?: ReactNode
  open?: boolean
  openThoughts?: boolean
  showOperationStatus?: boolean
  showAllCommandLines?: boolean
  openOutput?: boolean
}

type ToolOperationRowProps = {
  operation: ToolSummaryOperation
  failedSuffix: string | undefined
  showOperationStatus: boolean
  isOpen: boolean
  showAllCommandLines: boolean
  openOutput: boolean
}

function CodeTarget({
  command,
  language,
  highlightingEnabled,
  showAllCommandLines,
}: {
  command: string
  language: string
  highlightingEnabled: boolean
  showAllCommandLines: boolean
}) {
  const [showAll, setShowAll] = useState(false)
  const allLinesVisible = showAll || showAllCommandLines
  const lines = command.split('\n')
  const lineCount = lines.length - (command.endsWith('\n') ? 1 : 0)
  const hasMore = lineCount > 8
  const displayCode =
    hasMore && !allLinesVisible ? lines.slice(0, 8).join('\n') : command

  return (
    <div className="chat-tool-shell-target">
      <SyntaxCodeBlock
        className="chat-tool-shell-code"
        code={command}
        displayCode={displayCode}
        language={language}
        lineClassName="chat-tool-shell-line"
        highlightingEnabled={highlightingEnabled}
        preserveTrailingEmptyLine={displayCode !== command}
      />
      {hasMore && !allLinesVisible ? (
        <button
          className="chat-tool-shell-expand"
          onClick={() => {
            setShowAll(true)
          }}
          type="button"
        >
          Show all {lineCount} lines
        </button>
      ) : null}
    </div>
  )
}

function ToolOperationRow({
  operation,
  failedSuffix,
  showOperationStatus,
  isOpen,
  showAllCommandLines,
  openOutput,
}: ToolOperationRowProps) {
  const target =
    typeof operation.target === 'string' && operation.target.length > 0
      ? operation.target
      : undefined
  const hasTarget = target !== undefined
  const codeLanguage = codeToolLanguages.get(operation.tool)
  const failure = operation.failure
  const isDenied = failure?.type === 'denied'

  return (
    <li
      data-has-target={hasTarget ? 'true' : 'false'}
      data-failed={operation.failed === true ? 'true' : 'false'}
      data-denied={isDenied ? 'true' : undefined}
      data-code-command={
        codeLanguage !== undefined && hasTarget ? 'true' : undefined
      }
      data-has-status={
        !showOperationStatus ||
        (operation.failed === undefined && failedSuffix !== undefined)
          ? 'false'
          : undefined
      }
    >
      <span className="chat-tool-name">{operation.tool}</span>
      {hasTarget ? (
        codeLanguage === undefined ? (
          <code className="chat-tool-target">{target}</code>
        ) : (
          <CodeTarget
            command={target}
            language={codeLanguage}
            highlightingEnabled={isOpen}
            showAllCommandLines={showAllCommandLines}
          />
        )
      ) : null}
      {showOperationStatus &&
      (operation.failed !== undefined || failedSuffix === undefined) ? (
        <span
          className="chat-tool-operation-status"
          role="img"
          aria-label={
            isDenied
              ? 'Denied'
              : operation.failed === true
                ? 'Failed'
                : 'Succeeded'
          }
        >
          {isDenied ? '⊘' : operation.failed === true ? '✕' : '✓'}
        </span>
      ) : null}
      {failure === undefined ? null : (
        <ToolFailureDetails failure={failure} openOutput={openOutput} />
      )}
    </li>
  )
}

function ToolFailureDetails({
  failure,
  openOutput,
}: {
  failure: ToolFailure
  openOutput: boolean
}) {
  const [outputOpen, setOutputOpen] = useState(openOutput)
  const outputId = useId()
  const outputRef = useRef<HTMLPreElement>(null)

  useEffect(() => {
    if (outputOpen && outputRef.current !== null) {
      outputRef.current.scrollTop = outputRef.current.scrollHeight
    }
  }, [outputOpen])

  return (
    <div className="chat-tool-failure-details">
      <div className="chat-tool-failure-message">
        <div className="chat-tool-failure-title">{failure.title}</div>
        {failure.reason === undefined ? null : (
          <div className="chat-tool-failure-reason">{failure.reason}</div>
        )}
      </div>
      {failure.type !== 'failed' || failure.output === undefined ? null : (
        <>
          <button
            aria-controls={outputId}
            aria-expanded={outputOpen}
            className="chat-tool-output-toggle"
            onClick={() => {
              setOutputOpen(!outputOpen)
            }}
            type="button"
          >
            {outputOpen ? 'Hide output' : 'Show output'}
          </button>
          <pre
            aria-label="Output"
            className="chat-tool-output"
            hidden={!outputOpen}
            id={outputId}
            ref={outputRef}
            role="region"
            tabIndex={0}
          >
            {failure.output.split('\n').map((line, index) => (
              <Fragment key={`${String(index)}:${line}`}>
                {index === 0 ? null : '\n'}
                <span className="chat-tool-output-line">{line}</span>
              </Fragment>
            ))}
          </pre>
        </>
      )}
    </div>
  )
}

export function summarizeToolGroupItems(
  items: readonly ToolGroupItem[],
): string {
  const thoughtCount = items.filter((item) => item.type === 'thinking').length
  let fileEditCount = 0
  let fileEditTarget: string | undefined
  const toolCounts = new Map<string, number>()
  for (const item of items) {
    if (item.type === 'tool_use') {
      if (fileEditToolNames.has(item.tool)) {
        fileEditCount += 1
        fileEditTarget ??= item.target
      } else {
        toolCounts.set(item.tool, (toolCounts.get(item.tool) ?? 0) + 1)
      }
    }
  }
  const fileEditSummary =
    fileEditCount === 1 && fileEditTarget !== undefined && fileEditTarget !== ''
      ? `Edit ${getFileName(fileEditTarget)}`
      : fileEditCount > 0
        ? `Edit ×${String(fileEditCount)}`
        : undefined
  const summary = [
    ...(thoughtCount > 0 ? [`Thought ×${String(thoughtCount)}`] : []),
    ...(fileEditSummary === undefined ? [] : [fileEditSummary]),
    ...[...toolCounts].map(([tool, count]) => `${tool} ×${String(count)}`),
  ]
  return summary.join(' · ')
}

function getFileName(target: string): string {
  const fileName = target.split(/[\\/]/).at(-1)
  return fileName === undefined || fileName === '' ? target : fileName
}

const thoughtCharacterSegmenter = new Intl.Segmenter(undefined, {
  granularity: 'grapheme',
})

function countThoughtCharacters(text: string): number {
  return [...thoughtCharacterSegmenter.segment(text)].length
}

export function ToolSummary({
  summary,
  operations,
  items,
  children,
  open = false,
  openThoughts = false,
  showOperationStatus = true,
  showAllCommandLines = false,
  openOutput = false,
}: ToolSummaryProps) {
  const [isOpen, setIsOpen] = useState(open)
  const failedSuffix = summary.match(/· \d+ failed$/)?.[0]
  const summaryText =
    failedSuffix === undefined
      ? summary
      : summary.slice(0, -failedSuffix.length).trimEnd()
  const hasGroupedItems = items !== undefined && items.length > 0
  const hasOperations = operations.length > 0 || hasGroupedItems
  const thoughtCount =
    items?.filter((item) => item.type === 'thinking').length ?? 0
  const toolCallCount =
    items?.filter((item) => item.type === 'tool_use').length ?? 0
  const expandedSummary = hasGroupedItems
    ? [
        ...(thoughtCount > 0
          ? [`${String(thoughtCount)} thought${thoughtCount === 1 ? '' : 's'}`]
          : []),
        ...(toolCallCount > 0
          ? [
              `${String(toolCallCount)} tool call${toolCallCount === 1 ? '' : 's'}`,
            ]
          : []),
      ].join(' · ')
    : `${String(operations.length)} tool call${operations.length === 1 ? '' : 's'}`

  return (
    <details
      className="chat-tool-summary"
      data-has-operations={hasOperations ? 'true' : 'false'}
      open={isOpen}
      onToggle={(event) => {
        setIsOpen(event.currentTarget.open)
      }}
    >
      <summary>
        {hasOperations && isOpen ? (
          <>
            <span className="chat-tool-summary-text">{expandedSummary}</span>
            <span className="chat-tool-summary-collapse">‹ Collapse</span>
          </>
        ) : failedSuffix === undefined ? (
          operations.length > 0 ? (
            <span className="chat-tool-summary-text">{summary}</span>
          ) : (
            summary
          )
        ) : (
          <>
            <span className="chat-tool-summary-text">{summaryText}</span>
            <span className="chat-tool-summary-failed">{failedSuffix}</span>
          </>
        )}
      </summary>
      {children}
      {hasGroupedItems ? (
        <ul className="chat-tool-operations">
          {items.map((item, index) =>
            item.type === 'thinking' ? (
              <li
                className="chat-tool-thought"
                key={`thought-${String(index)}`}
              >
                <details open={openThoughts}>
                  <summary>
                    <span className="chat-tool-name">Thought</span>
                    <span className="chat-tool-thought-preview">
                      {item.text}
                    </span>
                    <span className="chat-tool-thought-length">
                      {countThoughtCharacters(item.text)} chars
                    </span>
                  </summary>
                  <p className="chat-tool-thought-full">{item.text}</p>
                </details>
              </li>
            ) : (
              <ToolOperationRow
                key={`${String(index)}-${item.tool}-${item.target ?? ''}`}
                operation={item}
                failedSuffix={undefined}
                showOperationStatus={showOperationStatus}
                isOpen={isOpen}
                showAllCommandLines={showAllCommandLines}
                openOutput={openOutput}
              />
            ),
          )}
        </ul>
      ) : operations.length > 0 ? (
        <ul className="chat-tool-operations">
          {operations.map((operation, index) => (
            <ToolOperationRow
              key={`${String(index)}-${operation.tool}-${operation.target ?? ''}`}
              operation={operation}
              failedSuffix={failedSuffix}
              showOperationStatus={showOperationStatus}
              isOpen={isOpen}
              showAllCommandLines={showAllCommandLines}
              openOutput={openOutput}
            />
          ))}
        </ul>
      ) : null}
    </details>
  )
}
