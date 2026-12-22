import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { copyCommandFromCard } from '#components/permission-command-helpers.test'
import { PermissionDeniedCard } from '#components/permission-denied-card'
import type { ChatItem } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const operation: Extract<ChatItem, { type: 'permission_denied' }> = {
  type: 'permission_denied',
  seq: 1,
  toolUseId: 'tool-call-example',
  tool: 'Bash',
  inputSummary: 'A shell operation was denied.',
  reason: '[Sensitive Operation]',
  retryable: true,
  resolved: false,
  resolution: null,
}

function renderCard(
  overrides: Partial<Parameters<typeof PermissionDeniedCard>[0]> = {},
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <PermissionDeniedCard
        message={operation}
        canRetry
        actionsReady
        pendingAction={null}
        canDismiss
        onRetry={() => undefined}
        onDismiss={() => undefined}
        {...overrides}
      />,
    )
  })
}

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('renders the denied operation and offers a one-time retry', () => {
  renderCard()

  const snapshot = () => {
    const card = container.querySelector<HTMLElement>('article')
    const heading = container.querySelector<HTMLElement>('h2')
    const input = container.querySelector<HTMLElement>(
      '.permission-denied-input',
    )
    const cardStyle = card === null ? null : getComputedStyle(card)
    const headingStyle = heading === null ? null : getComputedStyle(heading)
    const inputStyle = input === null ? null : getComputedStyle(input)
    return {
      cardClassName: card?.className,
      cardBorderColor: cardStyle?.borderTopColor ?? null,
      cardBorderRadius: cardStyle?.borderTopLeftRadius ?? null,
      heading: heading?.textContent,
      headingColor: headingStyle?.color ?? null,
      tool: container.querySelector('.permission-tool')?.textContent,
      input: input?.textContent,
      inputStyles:
        inputStyle === null
          ? null
          : {
              backgroundColor: inputStyle.backgroundColor,
              whiteSpace: inputStyle.whiteSpace,
              overflowWrap: inputStyle.overflowWrap,
            },
      reason: container.querySelector('.permission-denied-reason')?.textContent,
      button: Array.from(container.querySelectorAll('button'), (button) => ({
        text: button.textContent,
        disabled: button.disabled,
      })),
    }
  }

  expect(snapshot()).toEqual({
    cardClassName: 'chat-permission-card chat-permission-denied-card',
    cardBorderColor: 'rgb(251, 191, 36)',
    cardBorderRadius: '0px',
    heading: 'Operation denied',
    headingColor: 'rgb(251, 191, 36)',
    tool: 'Bash',
    input: 'A shell operation was denied.',
    inputStyles: {
      backgroundColor: 'rgb(19, 19, 19)',
      whiteSpace: 'pre-wrap',
      overflowWrap: 'anywhere',
    },
    reason: '[Sensitive Operation]',
    button: [
      { text: 'Allow and retry', disabled: false },
      { text: 'Dismiss', disabled: false },
    ],
  })
})

it('highlights a denied Bash command while preserving its line breaks', async () => {
  const command = `printf '%s\\n' 'Checking preview'
git status --short`
  renderCard({
    message: {
      ...operation,
      inputSummary: 'A shell command was denied.',
      command,
    },
  })

  const snapshot = () => {
    const code = container.querySelector('.permission-denied-input code')
    return {
      code: code?.textContent ?? null,
      hasColoredToken:
        code !== null && code.querySelector('span[style]') !== null,
    }
  }

  await act(async () => {
    const { highlightCode } = await import('./syntax-highlighter')
    await highlightCode(command, 'bash')
  })

  expect(snapshot()).toEqual({ code: command, hasColoredToken: true })
})

it('formats separators in a denied command without changing its source value', () => {
  const command = `printf '%s\\n' "keep && quoted" && printf '%s\\n' ./sample/long/path | sed 's/path/file/'`
  const message = { ...operation, command }
  renderCard({ message })

  const snapshot = () => ({
    displayedCommand: container.querySelector('.permission-denied-input code')
      ?.textContent,
    messageCommand: message.command,
  })

  expect(snapshot()).toEqual({
    displayedCommand: `printf '%s\\n' "keep && quoted" &&\n  printf '%s\\n' ./sample/long/path |\n  sed 's/path/file/'`,
    messageCommand: command,
  })
})

it('copies the original denied command instead of its formatted preview', async () => {
  const originalCommand = `printf '%s' "keep && quoted" && printf done`
  renderCard({ message: { ...operation, command: originalCommand } })

  expect(await copyCommandFromCard(container, originalCommand)).toEqual({
    copyButtonLabel: 'Copy code',
    copiedCommands: [[originalCommand]],
  })
})

it('sends no retry action for denials without a classifier verdict', () => {
  renderCard({
    message: {
      ...operation,
      reason: 'Classifier unavailable',
      retryable: false,
    },
  })

  const snapshot = () => ({
    buttons: Array.from(
      container.querySelectorAll('button'),
      (button) => button.textContent,
    ),
    reason: container.querySelector('.permission-denied-reason')?.textContent,
    unavailable: container.querySelector('.permission-denied-unavailable')
      ?.textContent,
  })

  expect(snapshot()).toEqual({
    buttons: ['Dismiss'],
    reason: 'Classifier unavailable',
    unavailable:
      'Auto mode did not review this call. For example, a hook may have changed another call in the same response. This call was not judged unsafe, and Claude will retry it automatically. No action is needed.',
  })
})

it.each<{
  variant: string
  fields: Partial<typeof operation>
  target: string
  input: string
  reasonLines: string[]
}>([
  {
    variant: 'a command and a reason',
    fields: { command: 'printf done', reason: 'Classifier unavailable' },
    target: 'printf done',
    input: 'printf done',
    reasonLines: ['Reason: Classifier unavailable'],
  },
  {
    variant: 'neither a command nor a reason',
    fields: { reason: null },
    target: 'Bash',
    input: 'A shell operation was denied.',
    reasonLines: [],
  },
])(
  'collapses a denial that Claude retried with $variant',
  ({ fields, target, input, reasonLines }) => {
    renderCard({
      message: {
        ...operation,
        ...fields,
        retryable: false,
        resolved: true,
        resolution: 'approved',
      },
    })

    const details = requireElement(container.querySelector('details'))
    const snapshot = () => ({
      summary: container.querySelector('summary')?.textContent,
      expanded: details.open,
      heading: container.querySelector('h2')?.textContent,
      paragraphs: Array.from(
        container.querySelectorAll('p'),
        (paragraph) => paragraph.textContent,
      ),
      input: container.querySelector('pre')?.textContent,
      buttons: Array.from(
        container.querySelectorAll('button'),
        (button) => button.textContent,
      ),
    })
    const content = {
      summary: `Not reviewed · Retried by Claude ${target} ▸`,
      heading: 'Claude retried this call and it succeeded',
      paragraphs: [
        'Auto mode did not review the first call, so it did not run. It was not judged unsafe. No action is needed.',
        'Bash',
        ...reasonLines,
      ],
      input,
      buttons: [],
    }
    expect(snapshot()).toEqual({ ...content, expanded: false })

    act(() => {
      requireElement(container.querySelector('summary')).click()
    })

    expect(snapshot()).toEqual({ ...content, expanded: true })
  },
)

it.each([
  { layout: 'desktop', mobile: false, height: 32 },
  { layout: 'phone', mobile: true, height: 44 },
])(
  'keeps a long retried command on one $height px row on $layout',
  async ({ mobile, height }) => {
    await page.viewport(390, 800)
    container.style.width = '390px'
    if (mobile) {
      container.className = 'conversation-pane'
      container.dataset['mobile'] = 'true'
    }
    renderCard({
      message: {
        ...operation,
        command: `printf '%s' '${'sample/'.repeat(60)}'`,
        retryable: false,
        resolved: true,
        resolution: 'approved',
      },
    })

    const summary = requireElement(container.querySelector('summary'))
    const command = requireElement(summary.querySelector('code'))
    const snapshot = () => ({
      height: summary.getBoundingClientRect().height,
      summaryFits: summary.scrollWidth <= summary.clientWidth,
      commandTruncated: command.scrollWidth > command.clientWidth,
    })

    expect(snapshot()).toEqual({
      height,
      summaryFits: true,
      commandTruncated: true,
    })
  },
)

it('reports the sent retry for a denial that the user approved', () => {
  renderCard({
    message: { ...operation, resolved: true, resolution: 'approved' },
  })

  const snapshot = () => ({
    heading: container.querySelector('h2')?.textContent,
    complete: container.querySelector('.permission-denied-complete')
      ?.textContent,
    buttons: Array.from(
      container.querySelectorAll('button'),
      (button) => button.textContent,
    ),
  })

  expect(snapshot()).toEqual({
    heading: 'Retry approved',
    complete: 'The one-time retry instruction was sent.',
    buttons: [],
  })
})

it('calls the dismissal action when Dismiss is pressed', () => {
  const onDismiss = vi.fn()
  renderCard({ onDismiss })
  act(() => {
    requireElement(
      Array.from(container.querySelectorAll('button')).find(
        (button) => button.textContent === 'Dismiss',
      ) ?? null,
    ).click()
  })

  expect(onDismiss.mock.calls).toEqual([[]])
})

it('disables dismissal while the retry action is pending', () => {
  renderCard({
    pendingAction: {
      action: 'retry',
      status: 'sending',
      requestId: 'fixture-request-id',
    },
  })

  expect(
    Array.from(container.querySelectorAll('button'), (button) => ({
      text: button.textContent,
      disabled: button.disabled,
      busy: button.getAttribute('aria-busy'),
    })),
  ).toEqual([
    { text: 'Sending…', disabled: true, busy: 'true' },
    { text: 'Dismiss', disabled: true, busy: 'false' },
  ])
})

it.each([
  { verdict: 'with', retryable: true },
  { verdict: 'without', retryable: false },
])(
  'shows a dismissed denial $verdict a verdict as a collapsed command row that can expand',
  ({ retryable }) => {
    renderCard({
      message: {
        ...operation,
        retryable,
        resolved: true,
        resolution: 'dismissed',
      },
    })

    const details = requireElement(container.querySelector('details'))
    const snapshot = () => ({
      summary: container.querySelector('summary')?.textContent,
      expanded: details.open,
      heading: container.querySelector('h2')?.textContent,
    })
    expect(snapshot()).toEqual({
      summary: 'Operation denied · Dismissed Bash ▸',
      expanded: false,
      heading: 'Operation denied',
    })

    act(() => {
      requireElement(container.querySelector('summary')).click()
    })

    expect(snapshot()).toEqual({
      summary: 'Operation denied · Dismissed Bash ▸',
      expanded: true,
      heading: 'Operation denied',
    })
  },
)

it('keeps a long dismissed command summary within a narrow viewport', async () => {
  await page.viewport(320, 800)
  container.style.width = '320px'
  const command = `printf '%s' '${'sample/'.repeat(60)}'`
  renderCard({
    message: {
      ...operation,
      command,
      resolved: true,
      resolution: 'dismissed',
    },
  })

  const summary = requireElement(container.querySelector('summary'))
  const card = requireElement(container.querySelector('article'))
  const commandElement = requireElement(summary.querySelector('code'))
  const chevron = requireElement(
    summary.querySelector('.permission-denied-chevron'),
  )
  const snapshot = () => {
    const summaryBounds = summary.getBoundingClientRect()
    const cardBounds = card.getBoundingClientRect()
    return {
      viewportWidth: window.innerWidth,
      command: commandElement.textContent,
      summaryFits: summary.scrollWidth <= summary.clientWidth,
      summaryWithinCard: summaryBounds.right <= cardBounds.right,
      chevronWidth: chevron.getBoundingClientRect().width,
    }
  }

  expect(snapshot()).toEqual({
    viewportWidth: 320,
    command,
    summaryFits: true,
    summaryWithinCard: true,
    chevronWidth: 24,
  })
})

it('calls the retry action once when the button is pressed', () => {
  const onRetry = vi.fn()
  renderCard({ onRetry })
  act(() => {
    requireElement(container.querySelector('button')).click()
  })

  const snapshot = () => ({
    calls: onRetry.mock.calls,
    sendingLabel: container.querySelector('button')?.textContent,
  })

  expect(snapshot()).toEqual({ calls: [[]], sendingLabel: 'Allow and retry' })
})
