import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { PendingCards } from '#components/pending-cards'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import { clearSessionAttachments } from '#components/use-attachments'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import type { PendingCard, Session, SessionActions } from '#types'

vi.mock('#components/bang-command', () => ({
  BangCommandActions: ({
    sessionId,
    sessionTitle,
  }: {
    sessionId: string
    sessionTitle: string
  }) => (
    <button data-command-session={sessionId} data-command-title={sessionTitle}>
      Run command
    </button>
  ),
}))

const viewedFrom = vi.hoisted(() => ({ hostname: null as string | null }))

vi.mock('#components/web-ui-target-url', async (importOriginal) => {
  const original =
    await importOriginal<typeof import('#components/web-ui-target-url')>()
  const webUiTargetUrl: typeof original.webUiTargetUrl = (target, hostname) =>
    original.webUiTargetUrl(target, viewedFrom.hostname ?? hostname)
  return { ...original, webUiTargetUrl }
})

const session: Session = {
  id: 'sample-parent',
  category: 'needs_action',
  kind: null,
  isPaused: false,
  title: 'Review the sample flow',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/sample',
  project: 'sample flow',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const proposal: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: {
    type: 'proposal',
    seq: 1,
    title: 'Choose a sample option',
    summary: 'Select one sample option.',
    options: [
      {
        label: 'First option',
        description: 'The first sample choice.',
        pros: [],
        cons: [],
        recommended: true,
      },
      {
        label: 'Second option',
        description: 'The second sample choice.',
        pros: [],
        cons: [],
        recommended: false,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    createdAt: '2026-01-01T00:00:00Z',
    comment: null,
  },
}

const commandProposal: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: {
    type: 'proposal',
    seq: 7,
    title: 'Review the sample command',
    summary: 'Check `! inspect-sample` before choosing an option.',
    options: [
      {
        label: 'Inspect first',
        description: null,
        pros: [],
        cons: [],
        recommended: true,
      },
      {
        label: 'Skip the check',
        description: null,
        pros: [],
        cons: [],
        recommended: false,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    createdAt: '2026-01-01T00:00:30Z',
    comment: null,
  },
}

const todoItem = {
  type: 'todo',
  seq: 2,
  title: 'Check the sample result',
  detail: 'Open the sample result and review it.',
  folded: false,
  addedFolded: false,
  completed: false,
  resolution: null,
  createdAt: '2026-01-01T00:01:00Z',
  comment: null,
} satisfies Extract<PendingCard['item'], { type: 'todo' }>

const todo: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: todoItem,
}

function cardWithImage(card: PendingCard): PendingCard {
  if (card.item.type === 'proposal') {
    return {
      ...card,
      item: {
        ...card.item,
        summary: '![Sample image](/api/images/sample.png)',
      },
    }
  }
  return {
    ...card,
    item: { ...card.item, detail: '![Sample image](/api/images/sample.png)' },
  }
}

function getImageLightboxState() {
  return {
    sheetOpen: document.querySelector('.pending-cards-sheet') !== null,
    listOpen: document.querySelector('.pending-cards-list') !== null,
    cardOpen:
      document.querySelector(
        '.pending-card-row-trigger[aria-expanded="true"]',
      ) !== null,
    lightboxOpen: document.querySelector('dialog') !== null,
  }
}

const laterTodo: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: { ...todoItem, seq: 8, folded: true, addedFolded: true },
}

const laterTodoFromChild: PendingCard = {
  sessionId: 'sample-child-later',
  sessionTitle: 'Update the sample guide',
  item: {
    type: 'todo',
    seq: 9,
    title: 'Check the sample guide later',
    detail: 'Review the sample guide after the next update.',
    folded: true,
    addedFolded: false,
    completed: false,
    resolution: null,
    createdAt: '2026-01-01T00:03:00Z',
    comment: null,
  },
}

const childReview = sessionWaitingForCritReview('sample-child', {
  ancestorSessionIds: [session.id],
  title: 'Review the sample output',
})

let container: HTMLDivElement
let root: Root | null = null

function props(
  overrides: Partial<ComponentProps<typeof PendingCards>> = {},
): ComponentProps<typeof PendingCards> {
  return {
    session,
    sessions: [],
    cards: [todo, proposal],
    isMobile: false,
    actions,
    actionsReady: true,
    onOpenChange: vi.fn(),
    onAction: vi.fn(() => Promise.resolve(true)),
    onSelectSession: vi.fn(),
    onCardEditingChange: vi.fn(),
    ...overrides,
  }
}

function render(componentProps: ComponentProps<typeof PendingCards>) {
  root ??= createRoot(container)
  act(() => {
    root?.render(<PendingCards {...componentProps} />)
  })
}

function requireElement<T extends Element>(element: T | null | undefined): T {
  if (element === null || element === undefined) {
    throw new Error('Expected element was not rendered')
  }
  return element
}

async function click(selector: string) {
  await act(async () => {
    await userEvent.click(requireElement(document.querySelector(selector)))
  })
}

async function clickRow(index: number) {
  await act(async () => {
    await userEvent.click(
      requireElement(
        document.querySelectorAll<HTMLButtonElement>(
          '.pending-card-row-trigger',
        )[index] ?? null,
      ),
    )
  })
}

async function pasteFile(textarea: HTMLTextAreaElement, file: File) {
  const event = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'clipboardData', { value: { files: [file] } })
  await act(async () => {
    textarea.dispatchEvent(event)
    const deadline = Date.now() + 1_000
    while (
      document.querySelector('.attachment-preview-item') === null &&
      Date.now() < deadline
    ) {
      await new Promise((resolve) => window.setTimeout(resolve, 10))
    }
  })
}

beforeEach(() => {
  container = document.createElement('div')
  container.style.paddingTop = 'calc(100dvh - 80px)'
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
  viewedFrom.hostname = null
  vi.unstubAllGlobals()
  clearSessionAttachments(session.id)
  clearSessionAttachments('draft-session')
  clearSessionAttachments('attachment-session')
})

it('counts mixed cards in one line and opens the oldest item first', async () => {
  render(props())

  const line = requireElement(document.querySelector('.pending-cards-line'))
  async function getRenderedPendingState() {
    const lineParts = Array.from(line.children, (part) => part.textContent)
    await click('.pending-cards-line')
    return {
      lineParts,
      expandedTitle: document.querySelector(
        '.pending-card-row-trigger[aria-expanded="true"] strong',
      )?.textContent,
    }
  }

  expect(await getRenderedPendingState()).toEqual({
    lineParts: ['', '2 waiting for you', '1 proposal · 1 to-do', '▴'],
    expandedTitle: 'Choose a sample option',
  })
})

it('renders pending proposal details without conversation headings', () => {
  render(props({ cards: [proposal], defaultOpen: true }))

  function getRenderedProposal() {
    const commentLabel = document.querySelector('.chat-proposal-comment-label')
    return {
      cardHeading: document.querySelector('.chat-proposal-card h2')
        ?.textContent,
      repeatedTitle: document.querySelector('.chat-proposal-card h3')
        ?.textContent,
      rowTitle: document.querySelector('.pending-card-row-trigger strong')
        ?.textContent,
      commentPlaceholder: document.querySelector<HTMLTextAreaElement>(
        '.chat-proposal-comment',
      )?.placeholder,
      commentLabelClass: commentLabel?.className,
      commentFontSize: getComputedStyle(
        requireElement(
          document.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
        ),
      ).fontSize,
      footerHint: document.querySelector('.chat-proposal-hint')?.textContent,
    }
  }

  expect(getRenderedProposal()).toEqual({
    cardHeading: undefined,
    repeatedTitle: undefined,
    rowTitle: 'Choose a sample option',
    commentPlaceholder: 'Comment (optional)',
    commentLabelClass: 'chat-proposal-comment-label pending-card-comment-label',
    commentFontSize: '13px',
    footerHint: '1 / 2 to pick · ⌘↵ to send',
  })
})

it('uses a 16px comment field in the phone sheet', () => {
  render(props({ cards: [proposal], isMobile: true, defaultOpen: true }))

  function getCommentFontSize() {
    return getComputedStyle(
      requireElement(
        document.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
      ),
    ).fontSize
  }

  expect(getCommentFontSize()).toBe('16px')
})

it('provides the own session context for a command in a pending proposal', () => {
  render(props({ cards: [commandProposal], defaultOpen: true }))

  function getCommandContext() {
    const commandAction = document.querySelector(
      '.bang-command-inline [data-command-session]',
    )
    return {
      sessionId: commandAction?.getAttribute('data-command-session'),
      sessionTitle: commandAction?.getAttribute('data-command-title'),
    }
  }
  expect(getCommandContext()).toEqual({
    sessionId: session.id,
    sessionTitle: session.title,
  })
})

it('routes number shortcuts to the proposal that is open in the list', async () => {
  render(props())
  await click('.pending-cards-line')
  await act(async () => {
    await userEvent.keyboard('2')
  })

  expect(
    Array.from(
      document.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (input) => input.checked,
    ),
  ).toEqual([false, true])
})

it('sends the selected proposal with Command+Enter in the open list', async () => {
  const onAction = vi.fn<ComponentProps<typeof PendingCards>['onAction']>(() =>
    Promise.resolve(true),
  )
  render(props({ cards: [proposal], onAction }))
  await click('.pending-cards-line')
  await click('.chat-proposal-option input')
  await act(async () => {
    await userEvent.keyboard('{Meta>}{Enter}{/Meta}')
  })

  expect(onAction.mock.calls).toEqual([
    [
      'proposals/1/answer',
      {
        choice: 0,
        comment: null,
        expectedBody: {
          title: 'Choose a sample option',
          summary: 'Select one sample option.',
          options:
            proposal.item.type === 'proposal' ? proposal.item.options : [],
        },
      },
      undefined,
      undefined,
    ],
  ])
})

it('removes an answered proposal and opens the next waiting card', async () => {
  const onAction = vi.fn<ComponentProps<typeof PendingCards>['onAction']>(() =>
    Promise.resolve(true),
  )
  render(props({ onAction }))
  await click('.pending-cards-line')
  await click('.chat-proposal-option input')
  await click('.chat-proposal-actions .aw-button--primary')
  render(props({ cards: [todo], onAction }))

  function getRenderedPendingState() {
    return {
      proposal: document.querySelector('.chat-proposal-card') !== null,
      todo: document.querySelector('.chat-todo-card') !== null,
      openedTitle: document.querySelector(
        '.pending-card-row-trigger[aria-expanded="true"] strong',
      )?.textContent,
    }
  }

  expect(getRenderedPendingState()).toEqual({
    proposal: false,
    todo: true,
    openedTitle: 'Check the sample result',
  })
})

it('keeps proposal drafts when another row opens and the list closes', async () => {
  const draftProposal: PendingCard = {
    ...proposal,
    sessionId: 'draft-session',
    item: { ...proposal.item, seq: 41 },
  }
  const draftTodo: PendingCard = {
    ...todo,
    sessionId: 'draft-session',
    item: { ...todo.item, seq: 42, createdAt: '2026-01-01T00:02:00Z' },
  }
  render(props({ cards: [draftProposal, draftTodo] }))
  await click('.pending-cards-line')
  await act(async () => {
    const secondOption = document.querySelectorAll<HTMLInputElement>(
      '.chat-proposal-option input',
    )[1]
    await userEvent.click(requireElement(secondOption))
  })
  await act(async () => {
    await userEvent.type(
      requireElement(
        document.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
      ),
      'Keep this note for later.',
    )
  })
  await act(async () => {
    const secondRow = document.querySelectorAll<HTMLButtonElement>(
      '.pending-card-row-trigger',
    )[1]
    await userEvent.click(requireElement(secondRow))
  })
  await click('.pending-card-row-trigger')

  function getProposalDraft() {
    return {
      selected: Array.from(
        document.querySelectorAll<HTMLInputElement>(
          '.chat-proposal-option input',
        ),
        (input) => input.checked,
      ),
      comment: document.querySelector<HTMLTextAreaElement>(
        '.chat-proposal-comment',
      )?.value,
    }
  }

  expect(getProposalDraft()).toEqual({
    selected: [false, true],
    comment: 'Keep this note for later.',
  })
  await click('.pending-cards-line')
  await click('.pending-cards-line')
  expect(getProposalDraft()).toEqual({
    selected: [false, true],
    comment: 'Keep this note for later.',
  })
})

it('keeps a pasted attachment when another row opens and the list closes', async () => {
  const draftProposal: PendingCard = {
    ...proposal,
    sessionId: 'attachment-session',
    item: { ...proposal.item, seq: 51 },
  }
  const draftTodo: PendingCard = {
    ...todo,
    sessionId: 'attachment-session',
    item: { ...todoItem, seq: 52 },
  }
  render(props({ cards: [draftProposal, draftTodo] }))
  await click('.pending-cards-line')
  await clickRow(0)
  await pasteFile(
    requireElement(
      document.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
    ),
    new File(['sample attachment'], 'sample-notes.txt', {
      type: 'text/plain',
    }),
  )
  await clickRow(1)
  await click('.pending-cards-line')
  await click('.pending-cards-line')
  await clickRow(0)

  expect(
    Array.from(
      document.querySelectorAll('.attachment-preview-item span'),
      (item) => item.textContent,
    ),
  ).toEqual(['sample-notes.txt'])
})

it('keeps the selected row through new older items and opens its next row when removed', () => {
  const earlierChildTodo: PendingCard = {
    sessionId: 'sample-child-earlier',
    sessionTitle: 'Review the sample flow',
    item: {
      type: 'todo',
      seq: 10,
      title: 'Check the sample input first',
      detail: 'Review the input before choosing an option.',
      folded: false,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: '2025-12-31T23:59:00Z',
      comment: null,
    },
  }
  render(props({ cards: [proposal, todo], defaultOpen: true }))
  render(
    props({ cards: [earlierChildTodo, proposal, todo], defaultOpen: true }),
  )

  function expandedTitle() {
    return document.querySelector(
      '.pending-card-row-trigger[aria-expanded="true"] strong',
    )?.textContent
  }

  expect(expandedTitle()).toBe('Choose a sample option')
  render(props({ cards: [earlierChildTodo, todo], defaultOpen: true }))

  expect(expandedTitle()).toBe('Check the sample result')
})

it('closes the phone sheet after a failed answer and restores its draft', async () => {
  render(
    props({
      isMobile: true,
      onAction: () => Promise.resolve(false),
    }),
  )
  await click('.pending-cards-line')
  await click('.chat-proposal-option input')
  await act(async () => {
    await userEvent.type(
      requireElement(
        document.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
      ),
      'Keep this answer until the request succeeds.',
    )
  })
  await click('.chat-proposal-actions .aw-button--primary')
  const sheetClosed = document.querySelector('.pending-cards-sheet') === null
  await click('.pending-cards-line')

  function getFailedAnswerState() {
    return {
      sheetClosed,
      proposalVisible: document.querySelector('.chat-proposal-card') !== null,
      comment: document.querySelector<HTMLTextAreaElement>(
        '.chat-proposal-comment',
      )?.value,
    }
  }

  expect(getFailedAnswerState()).toEqual({
    sheetClosed: true,
    proposalVisible: true,
    comment: 'Keep this answer until the request succeeds.',
  })
})

it('marks the line and a session-deferred to-do as later', () => {
  render(props({ cards: [laterTodo], defaultOpen: true }))
  const line = requireElement(document.querySelector('.pending-cards-line'))

  function getRenderedPendingState() {
    return {
      laterOnly: line.parentElement?.getAttribute('data-later-only'),
      lineParts: Array.from(line.children, (part) => part.textContent),
      rowHeading: document.querySelector('.pending-card-row-heading')
        ?.textContent,
      detail: document.querySelector('.chat-todo-detail')?.textContent,
      commentPlaceholder:
        document.querySelector<HTMLTextAreaElement>('.chat-todo-comment')
          ?.placeholder,
      availableActions: Array.from(
        document.querySelectorAll('.chat-todo-footer button'),
        (button) => ({
          label: button.textContent,
          pressed: button.getAttribute('aria-pressed'),
        }),
      ),
    }
  }

  expect(getRenderedPendingState()).toEqual({
    laterOnly: 'true',
    lineParts: ['', 'To-do · later', 'Check the sample result', '▾'],
    rowHeading: 'Check the sample resultlater · set by the session',
    detail: 'Open the sample result and review it.',
    commentPlaceholder: 'Comment (optional)',
    availableActions: [
      { label: 'Mark done', pressed: null },
      { label: 'Reject', pressed: null },
      { label: '✓ Later', pressed: 'true' },
    ],
  })
})

it('outlines the Later control and places it at the right of the desktop row', () => {
  render(props({ cards: [laterTodo], defaultOpen: true }))

  function getLaterControlStyle() {
    const laterButton = requireElement(
      document.querySelector<HTMLButtonElement>('.chat-todo-later'),
    )
    const style = getComputedStyle(laterButton)
    const footer = requireElement(laterButton.closest('.chat-todo-footer'))
    return {
      pressed: laterButton.getAttribute('aria-pressed'),
      borderTopWidth: style.borderTopWidth,
      borderTopColor: style.borderTopColor,
      backgroundColor: style.backgroundColor,
      rightGap: Math.round(
        footer.getBoundingClientRect().right -
          laterButton.getBoundingClientRect().right,
      ),
    }
  }

  expect(getLaterControlStyle()).toEqual({
    pressed: 'true',
    borderTopWidth: '1px',
    borderTopColor: 'rgb(161, 161, 170)',
    backgroundColor: 'rgb(38, 38, 38)',
    rightGap: 0,
  })
})

it('uses the count in the line when every to-do is later', () => {
  render(props({ cards: [laterTodo, laterTodoFromChild] }))

  function getLaterLine() {
    const line = requireElement(document.querySelector('.pending-cards-line'))
    return {
      label: line.querySelector('.pending-cards-label')?.textContent,
      detail: line.querySelector('.pending-cards-detail')?.textContent,
      heading: document.querySelector('.pending-cards-header h2')?.textContent,
    }
  }

  expect(getLaterLine()).toEqual({
    label: '2 for later',
    detail: '',
    heading: undefined,
  })
})

it('uses gray accents for the later-only phone sheet', () => {
  render(props({ cards: [laterTodo], isMobile: true, defaultOpen: true }))

  function getLaterOnlyStyle() {
    return {
      lineState: document
        .querySelector('.pending-cards')
        ?.getAttribute('data-later-only'),
      sheetClass: document
        .querySelector('.pending-cards-sheet')
        ?.classList.contains('pending-cards-sheet--later-only'),
    }
  }
  expect(getLaterOnlyStyle()).toEqual({ lineState: 'true', sheetClass: true })
})

it('keeps the selected to-do open while Later moves it and toggles back', async () => {
  const activeProposal: PendingCard = {
    ...proposal,
    item: {
      type: 'proposal',
      seq: 11,
      title: 'Choose the sample schedule',
      summary: 'Select a schedule for the sample flow.',
      options: proposal.item.type === 'proposal' ? proposal.item.options : [],
      answer: null,
      resolved: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  }
  const onAction = vi.fn<ComponentProps<typeof PendingCards>['onAction']>(() =>
    Promise.resolve(true),
  )
  render(props({ cards: [activeProposal, todo], onAction, defaultOpen: true }))
  await clickRow(1)
  await click('.chat-todo-footer .chat-todo-later')
  render(
    props({
      cards: [activeProposal, { ...todo, item: { ...todoItem, folded: true } }],
      onAction,
      defaultOpen: true,
    }),
  )

  function getLaterSelection() {
    return {
      order: Array.from(
        document.querySelectorAll('.pending-card-row-trigger strong'),
        (item) => item.textContent,
      ),
      expanded: document.querySelector(
        '.pending-card-row-trigger[aria-expanded="true"] strong',
      )?.textContent,
      laterCount: document.querySelector('.pending-cards-later-count')
        ?.textContent,
    }
  }

  expect(getLaterSelection()).toEqual({
    order: ['Choose the sample schedule', 'Check the sample result'],
    expanded: 'Check the sample result',
    laterCount: '· 1 later',
  })
  await click('.chat-todo-footer .chat-todo-later')
  render(props({ cards: [activeProposal, todo], onAction, defaultOpen: true }))

  function getWaitingSelection() {
    return {
      expanded: document.querySelector(
        '.pending-card-row-trigger[aria-expanded="true"] strong',
      )?.textContent,
      laterCount: document.querySelector('.pending-cards-later-count')
        ?.textContent,
    }
  }
  expect(getWaitingSelection()).toEqual({
    expanded: 'Check the sample result',
    laterCount: undefined,
  })
  expect(onAction.mock.calls).toEqual([
    ['todos/2/fold', { folded: true }, undefined, undefined],
    ['todos/2/fold', { folded: false }, undefined, undefined],
  ])
})

it('orders a pending review with cards by its waiting time', () => {
  const oldestTodo: PendingCard = {
    ...todo,
    item: { ...todo.item, createdAt: '2001-01-01T00:00:00Z' },
  }
  render(
    props({ sessions: [childReview], cards: [oldestTodo], defaultOpen: true }),
  )

  expect(
    Array.from(
      document.querySelectorAll('.pending-card-row-trigger strong'),
      (item) => item.textContent,
    ),
  ).toEqual(['Check the sample result', 'crit のレビュー'])
})

it('opens the oldest item whenever the desktop list opens', async () => {
  render(props({ sessions: [childReview], cards: [] }))
  render(props({ sessions: [childReview], cards: [proposal] }))
  await click('.pending-cards-line')

  function getExpandedTitle() {
    return document.querySelector(
      '.pending-card-row-trigger[aria-expanded="true"] strong',
    )?.textContent
  }

  expect(getExpandedTitle()).toBe('Choose a sample option')
  await clickRow(1)
  await click('.pending-cards-line')
  await click('.pending-cards-line')

  expect(getExpandedTitle()).toBe('Choose a sample option')
})

it('opens the list on the requested row, also after it has been closed', async () => {
  const requestedKey = `${session.id}:todo:2`
  const onRequestedKeyHandled = vi.fn()
  const expandedTitle = () =>
    document.querySelector(
      '.pending-card-row-trigger[aria-expanded="true"] strong',
    )?.textContent
  render(props())
  render(props({ requestedKey, onRequestedKeyHandled }))
  const first = {
    expanded: expandedTitle(),
    handled: onRequestedKeyHandled.mock.calls.length,
  }

  render(props())
  await clickRow(0)
  await click('.pending-cards-line')
  render(props({ requestedKey, onRequestedKeyHandled }))
  const snapshot = () => ({ first, again: expandedTitle() })

  expect(snapshot()).toEqual({
    first: { expanded: 'Check the sample result', handled: 1 },
    again: 'Check the sample result',
  })
})

it('opens the child crit review from its pending row', async () => {
  render(props({ sessions: [childReview], cards: [], defaultOpen: true }))
  await click('.pending-card-review-open')

  expect(
    document
      .querySelector('.web-ui-pane.is-fullscreen iframe')
      ?.getAttribute('src'),
  ).toBe(`http://${location.hostname}:4100/${childReview.id}`)
})

it('keeps an opened crit pane mounted when its review leaves the list', async () => {
  render(props({ sessions: [childReview], cards: [], defaultOpen: true }))
  await click('.pending-card-review-open')
  render(props({ sessions: [], cards: [] }))

  expect(
    document
      .querySelector('.web-ui-pane.is-fullscreen iframe')
      ?.getAttribute('src'),
  ).toBe(`http://${location.hostname}:4100/${childReview.id}`)
})

it('opens the child conversation from the review From link', async () => {
  const onSelectSession = vi.fn()
  render(
    props({
      sessions: [childReview],
      cards: [],
      defaultOpen: true,
      onSelectSession,
    }),
  )
  await click('.pending-card-from')

  expect(onSelectSession.mock.calls).toEqual([[childReview.id]])
})

it('closes the desktop list with Escape and returns focus to the line', async () => {
  render(props({ defaultOpen: true }))
  await act(async () => {
    await userEvent.click(
      requireElement(document.querySelector('.chat-proposal-comment')),
    )
  })
  await act(async () => {
    await userEvent.keyboard('{Escape}')
  })

  function getEscapeState() {
    return {
      listOpen: document.querySelector('.pending-cards-list') !== null,
      lineExpanded: document
        .querySelector('.pending-cards-line')
        ?.getAttribute('aria-expanded'),
      focusReturned: document.activeElement?.matches('.pending-cards-line'),
    }
  }

  expect(getEscapeState()).toEqual({
    listOpen: false,
    lineExpanded: 'false',
    focusReturned: true,
  })
})

it.each([
  { name: 'proposal', card: cardWithImage(proposal) },
  { name: 'to-do', card: cardWithImage(todo) },
])(
  'keeps the phone $name sheet open after closing its image lightbox',
  async ({ card }) => {
    render(props({ cards: [card], isMobile: true }))
    await click('.pending-cards-line')
    await click('.image-lightbox-trigger')
    await act(async () =>
      userEvent.click(requireElement(document.querySelector('dialog')), {
        position: { x: 8, y: 8 },
      }),
    )

    expect(getImageLightboxState()).toEqual({
      sheetOpen: true,
      listOpen: false,
      cardOpen: true,
      lightboxOpen: false,
    })
  },
)

it('keeps the phone list open when Escape closes an image lightbox', async () => {
  render(props({ cards: [cardWithImage(proposal)], isMobile: true }))
  await click('.pending-cards-line')
  await click('.image-lightbox-trigger')
  await act(async () => userEvent.keyboard('{Escape}'))

  expect(getImageLightboxState()).toEqual({
    sheetOpen: true,
    listOpen: false,
    cardOpen: true,
    lightboxOpen: false,
  })
})

it('keeps the desktop list open when Escape closes an image lightbox', async () => {
  render(props({ cards: [cardWithImage(proposal)], defaultOpen: true }))
  await click('.image-lightbox-trigger')
  await act(async () => userEvent.keyboard('{Escape}'))

  expect(getImageLightboxState()).toEqual({
    sheetOpen: false,
    listOpen: true,
    cardOpen: true,
    lightboxOpen: false,
  })
})

it.each([
  { name: 'an IME composition', isComposing: true, role: null },
  { name: 'a menu', isComposing: false, role: 'menu' },
])(
  'leaves the desktop list open while Escape belongs to $name',
  ({ isComposing, role }) => {
    render(props({ defaultOpen: true }))
    const boundary = document.createElement('div')
    if (role !== null) boundary.setAttribute('role', role)
    document.body.append(boundary)
    const event = new KeyboardEvent('keydown', {
      key: 'Escape',
      bubbles: true,
      isComposing,
    })
    act(() => {
      boundary.dispatchEvent(event)
    })

    expect(document.querySelector('.pending-cards-list') !== null).toBe(true)
    boundary.remove()
  },
)

it('opens a tq link from a sheet that leaves the phone list open', async () => {
  const task = {
    number: 2048,
    title: 'Pass the retry limit through the config',
    state: 'todo',
    priority: 2,
    labels: [],
  }
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() =>
      Promise.resolve(
        new Response(JSON.stringify({ tasks: { found: [task], failed: [] } })),
      ),
    ),
  )
  const card: PendingCard = {
    ...todo,
    item: { ...todoItem, detail: 'Check tq-2048 first.' },
  }
  const items = createReferencedItemStores()
  root = createRoot(container)
  act(() => {
    root?.render(
      <ReferencedItemsContext.Provider value={items}>
        <MarkdownSessionLinksProvider sessions={[]} isMobile>
          <PendingCards
            {...props({ cards: [card], isMobile: true, defaultOpen: true })}
          />
        </MarkdownSessionLinksProvider>
      </ReferencedItemsContext.Provider>,
    )
  })
  // Lets the lookup answer. The link is renamed when it does, so clicking it
  // before that loses it.
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 50))
  })

  await click('.pending-cards-sheet .reference-link')
  const button = requireElement(
    document.querySelector<HTMLAnchorElement>('.reference-card-action > a'),
  )
  // Records the press without opening a tab.
  const press = vi.fn((event: Event) => {
    event.preventDefault()
  })
  button.addEventListener('click', press)
  await click('.reference-card-action > a')

  const getActual = () => ({
    presses: press.mock.calls.length,
    sheets: Array.from(document.querySelectorAll('[role="dialog"]'), (sheet) =>
      sheet.getAttribute('aria-label'),
    ),
  })
  expect(getActual()).toEqual({
    presses: 1,
    sheets: ['1 waiting for you'],
  })
})
