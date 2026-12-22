import { act, type ComponentProps, type ReactNode, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { ProposalCard } from '#components/proposal-card'
import { SessionViewPanelStack } from '#components/session-view-panel-stack'
import type { SessionLinkTarget } from '#types'

const { optimizeImageAttachmentMock } = vi.hoisted(() => ({
  optimizeImageAttachmentMock: vi.fn<(file: File) => Promise<File>>(),
}))

vi.mock('#lib/image-attachment', () => ({
  optimizeImageAttachment: optimizeImageAttachmentMock,
}))

type Props = ComponentProps<typeof ProposalCard>

const linkedSessionId = '11111111-1111-4111-8111-111111111111'
const linkedSession: SessionLinkTarget = {
  id: linkedSessionId,
  repo: 'example/toolkit',
  task: null,
  title: 'Inspect the retry path',
}
const onSelectSession = vi.fn<(id: string) => void>()

let container: HTMLDivElement
let root: Root | null = null

function props(overrides: Partial<Props> = {}): Props {
  return {
    sessionId: crypto.randomUUID(),
    seq: 7,
    title: 'When should the setting take effect?',
    summary: 'Choose how the change is introduced.',
    options: [
      {
        label: 'Use the existing flow',
        description: 'Explain the change before applying it.',
        pros: ['Small change'],
        cons: ['Adds one step'],
        recommended: true,
      },
      {
        label: 'Show the choice earlier',
        description: 'Move the choice before the next action.',
        pros: ['Clearer timing'],
        cons: [],
        recommended: false,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    isMobile: false,
    onAnswer: vi.fn(() => Promise.resolve(true)),
    ...overrides,
  }
}

function SessionTabHarness({ children }: { children: ReactNode }) {
  const [activeTabId, setActiveTabId] = useState('conversation')
  return (
    <SessionViewPanelStack
      tabs={[
        { id: 'conversation', label: 'Conversation' },
        { id: 'web-ui-1', label: 'web UI' },
      ]}
      activeTabId={activeTabId}
      visitedTabIds={new Set(['conversation', 'web-ui-1'])}
      panels={[{ id: 'web-ui-1', content: <div>Web UI</div> }]}
      onSelect={setActiveTabId}
    >
      {children}
    </SessionViewPanelStack>
  )
}

function renderCard(cardProps: Props, withSessionTabs = false) {
  root ??= createRoot(container)
  const card = (
    <MarkdownSessionLinksProvider
      sessions={[linkedSession]}
      onSelectSession={onSelectSession}
    >
      <ProposalCard {...cardProps} />
    </MarkdownSessionLinksProvider>
  )
  act(() => {
    root?.render(
      withSessionTabs ? <SessionTabHarness>{card}</SessionTabHarness> : card,
    )
  })
}

async function selectWebUiTab() {
  await act(async () => {
    await userEvent.click(
      requireElement(
        container.querySelector<HTMLButtonElement>(
          '#session-view-tab-web-ui-1',
        ),
      ),
    )
  })
}

function renderCards(cardProps: Props[]) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <MarkdownSessionLinksProvider
        sessions={[linkedSession]}
        onSelectSession={onSelectSession}
      >
        <>
          {cardProps.map((card, index) => (
            <ProposalCard
              {...card}
              key={`${card.sessionId ?? 'proposal'}-${String(card.seq)}-${String(index)}`}
            />
          ))}
        </>
      </MarkdownSessionLinksProvider>,
    )
  })
}

function positionCardLabelNearTop(
  firstCard: HTMLElement,
  label: HTMLLabelElement,
  scrollContainer: HTMLElement,
) {
  const spacer = document.createElement('div')
  spacer.style.height = '800px'
  firstCard.after(spacer)
  scrollContainer.scrollTop +=
    label.getBoundingClientRect().top -
    scrollContainer.getBoundingClientRect().top -
    40
  act(() => {
    scrollContainer.dispatchEvent(new Event('scroll'))
  })
  return scrollContainer.scrollTop
}

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

function setTextareaValue(textarea: HTMLTextAreaElement, value: string) {
  act(() => {
    const valueSetter = Reflect.getOwnPropertyDescriptor(
      textarea.constructor.prototype,
      'value',
    )?.set
    if (valueSetter !== undefined) {
      Reflect.apply(valueSetter, textarea, [value])
    }
    textarea.dispatchEvent(new Event('input', { bubbles: true }))
  })
}

async function pasteImage(textarea: HTMLTextAreaElement, file: File) {
  const event = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'clipboardData', { value: { files: [file] } })
  await act(async () => {
    textarea.dispatchEvent(event)
    await new Promise((resolve) => setTimeout(resolve, 10))
  })
}

async function dropImage(textarea: HTMLTextAreaElement, file: File) {
  const event = new Event('drop', { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'dataTransfer', {
    value: { types: ['Files'], files: [file], dropEffect: 'none' },
  })
  await act(async () => {
    textarea.dispatchEvent(event)
    await new Promise((resolve) => setTimeout(resolve, 10))
  })
  return event
}

function dispatchKey(target: EventTarget, key: string, metaKey = false) {
  const event = new KeyboardEvent('keydown', {
    key,
    metaKey,
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    target.dispatchEvent(event)
  })
  return event
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  onSelectSession.mockReset()
  optimizeImageAttachmentMock.mockReset()
  optimizeImageAttachmentMock.mockImplementation((file) =>
    Promise.resolve(file),
  )
  vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:proposal-image')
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

it('links session IDs in proposal summaries, options, and answers', () => {
  renderCards([
    props({
      summary: `Compare the choices with ${linkedSessionId}.`,
      options: props().options.map((option, index) =>
        index === 0
          ? {
              ...option,
              description: `Follow the detail in ${linkedSessionId}.`,
            }
          : option,
      ),
      answer: { choice: 0, comment: `See the result in ${linkedSessionId}.` },
      resolved: true,
    }),
  ])

  const links = Array.from(
    container.querySelectorAll<HTMLAnchorElement>('.chat-proposal-card a'),
  )
  act(() => {
    links.forEach((link) => {
      link.dispatchEvent(
        new MouseEvent('click', { bubbles: true, cancelable: true }),
      )
    })
  })

  const getActual = () => ({
    links: links.map((link) => ({
      text: link.textContent,
      href: link.getAttribute('href'),
    })),
    selectedSessions: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual({
    links: Array.from({ length: 3 }, () => ({
      text: linkedSession.title,
      href: `?session=${linkedSessionId}`,
    })),
    selectedSessions: Array.from({ length: 3 }, () => linkedSessionId),
  })
})

it('does not select an option when a hover card from its description is clicked', async () => {
  renderCard(
    props({
      options: props().options.map((option, index) =>
        index === 0
          ? { ...option, description: `Follow ${linkedSessionId}.` }
          : option,
      ),
    }),
  )
  const link = requireElement(
    container.querySelector<HTMLAnchorElement>(
      '.chat-proposal-option-description a.reference-link',
    ),
  )
  await act(async () => {
    await userEvent.hover(link)
    await new Promise((resolve) => setTimeout(resolve, 250))
  })
  const card = requireElement(document.querySelector('.reference-card'))

  await act(async () => userEvent.click(card))

  const getCheckedOptions = () =>
    Array.from(
      container.querySelectorAll<HTMLInputElement>('input[type="radio"]'),
    ).map((radio) => radio.checked)
  expect(getCheckedOptions()).toEqual([false, false])
})

it('renders the proposal heading, recommended option, and pros and cons', () => {
  renderCard(props())

  const snapshot = () => ({
    status: container.querySelector('h2')?.textContent,
    title: container.querySelector('h3')?.textContent,
    summary: container.querySelector('.chat-proposal-summary')?.textContent,
    groupRole: container
      .querySelector('.chat-proposal-options')
      ?.getAttribute('role'),
    options: Array.from(
      container.querySelectorAll<HTMLDivElement>('.chat-proposal-option'),
      (option) => ({
        text: option.textContent,
        checked: option.querySelector<HTMLInputElement>('input')?.checked,
        recommended: option.querySelector('.chat-proposal-recommended')
          ?.textContent,
      }),
    ),
    buttons: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-proposal-actions button',
      ),
      (button) => ({ text: button.textContent, disabled: button.disabled }),
    ),
    hint: container.querySelector('.chat-proposal-hint')?.textContent,
  })

  expect(snapshot()).toEqual({
    status: 'Proposal · waiting for your choice',
    title: 'When should the setting take effect?',
    summary: 'Choose how the change is introduced.',
    groupRole: 'radiogroup',
    options: [
      {
        text: 'Use the existing flowRecommendedExplain the change before applying it.+ Small change− Adds one step',
        checked: false,
        recommended: 'Recommended',
      },
      {
        text: 'Show the choice earlierMove the choice before the next action.+ Clearer timing',
        checked: false,
        recommended: undefined,
      },
    ],
    buttons: [
      { text: 'Choose', disabled: true },
      { text: 'Ask for another option', disabled: false },
    ],
    hint: '1 / 2 to pick · ⌘↵ to send',
  })
})

it('clears a selected option when the proposal is edited', async () => {
  const cardProps = props({ sessionId: 'session-edit' })
  renderCard(cardProps)
  await userEvent.click(
    requireElement(
      container.querySelector<HTMLLabelElement>('.chat-proposal-option-label'),
    ),
  )
  const selectedBeforeEdit = Array.from(
    container.querySelectorAll<HTMLInputElement>('.chat-proposal-option input'),
    (input) => input.checked,
  )

  renderCard({ ...cardProps, options: [...cardProps.options].reverse() })

  const snapshot = () => ({
    options: Array.from(
      container.querySelectorAll<HTMLDivElement>('.chat-proposal-option'),
      (option) => ({
        label: option.querySelector('.chat-proposal-option-label')?.textContent,
        checked: option.querySelector<HTMLInputElement>('input')?.checked,
      }),
    ),
    chooseDisabled: requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-proposal-actions button',
      ),
    ).disabled,
  })

  const getSnapshot = () => ({ selectedBeforeEdit, afterEdit: snapshot() })

  expect(getSnapshot()).toEqual({
    selectedBeforeEdit: [true, false],
    afterEdit: {
      options: [
        { label: 'Show the choice earlier', checked: false },
        { label: 'Use the existing flow', checked: false },
      ],
      chooseDisabled: true,
    },
  })
})

it('does not restore a choice without proposal content identity', () => {
  const sessionId = 'session-legacy-choice'
  const choiceStorageKey = `agent-watch-web:card-draft:${JSON.stringify([
    'proposal',
    sessionId,
    7,
    'choice',
  ])}`
  window.localStorage.setItem(choiceStorageKey, '1')
  renderCard(props({ sessionId }))

  const snapshot = () => ({
    selected: Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (input) => input.checked,
    ),
    chooseDisabled: requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-proposal-actions button',
      ),
    ).disabled,
  })

  expect(snapshot()).toEqual({ selected: [false, false], chooseDisabled: true })
})

it('renders proposal summaries and descriptions as markdown', () => {
  renderCard(
    props({
      summary: 'Compare **the options** in [the guide](https://example.test).',
      options: [
        {
          label: 'Use the existing flow',
          description:
            'Keep **the current flow** and [review details](https://example.test).',
          pros: [],
          cons: [],
          recommended: false,
        },
      ],
      resolved: true,
    }),
  )

  const snapshot = () => ({
    summary: container.querySelector('.chat-proposal-summary')?.innerHTML,
    description: container.querySelector('.chat-proposal-option-description')
      ?.innerHTML,
  })

  expect(snapshot()).toEqual({
    summary:
      '<p>Compare <strong>the options</strong> in <a href="https://example.test" target="_blank" rel="noopener noreferrer">the guide</a>.</p>',
    description:
      '<p>Keep <strong>the current flow</strong> and <a href="https://example.test" target="_blank" rel="noopener noreferrer">review details</a>.</p>',
  })
})

it('shows a saved image in an answered proposal comment', () => {
  renderCard(
    props({
      answer: {
        choice: 0,
        comment: '![Sample screenshot](/api/images/fixture-image.png)',
      },
      resolved: true,
    }),
  )

  const snapshot = () => ({
    status: container.querySelector('h2')?.textContent,
    comment: container.querySelector('.chat-proposal-answer-comment')
      ?.innerHTML,
    commentInput: container.querySelector('.chat-proposal-comment') !== null,
    attachmentPreview:
      container.querySelector('.attachment-preview-list') !== null,
  })

  expect(snapshot()).toEqual({
    status: 'Proposal · chose Use the existing flow',
    comment:
      '<p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge Sample screenshot"><img class="chat-user-image" alt="Sample screenshot" loading="lazy" decoding="async" src="/api/images/fixture-image.png"></button></p>',
    commentInput: false,
    attachmentPreview: false,
  })
})

it('keeps option labels phrasing-only and links associated with their radios', () => {
  renderCard(
    props({
      sessionId: 'session-alpha',
      options: [
        {
          label: 'Use the existing flow',
          description: 'Read [the guide](https://example.test).',
          pros: [],
          cons: [],
          recommended: false,
        },
      ],
    }),
  )

  const snapshot = () => {
    const option = container.querySelector('.chat-proposal-option')
    const input = option?.querySelector<HTMLInputElement>('input')
    const label = option?.querySelector<HTMLLabelElement>('label')
    const description = option?.querySelector(
      '.chat-proposal-option-description',
    )

    return {
      optionTag: option?.tagName,
      labelTargetsInput: label?.control === input,
      labelText: label?.textContent,
      labelLinkCount: label?.querySelectorAll('a').length,
      descriptionTag: description?.tagName,
      descriptionLink: description?.querySelector('a')?.getAttribute('href'),
    }
  }

  expect(snapshot()).toEqual({
    optionTag: 'DIV',
    labelTargetsInput: true,
    labelText: 'Use the existing flow',
    labelLinkCount: 0,
    descriptionTag: 'DIV',
    descriptionLink: 'https://example.test',
  })
})

it('selects an option from its description but not from its links or copy button', () => {
  renderCard(
    props({
      options: [
        {
          label: 'Use the existing flow',
          description:
            'Read [the guide](https://example.test).\n\n~~~text\nsample\n~~~',
          pros: [],
          cons: [],
          recommended: false,
        },
        {
          label: 'Show the choice earlier',
          description: 'Move the choice before the next action.',
          pros: [],
          cons: [],
          recommended: false,
        },
      ],
    }),
  )

  const firstDescription = requireElement(
    container.querySelector<HTMLParagraphElement>(
      '.chat-proposal-option-description p',
    ),
  )
  const secondDescription = requireElement(
    container.querySelectorAll<HTMLParagraphElement>(
      '.chat-proposal-option-description p',
    )[1] ?? null,
  )
  const link = requireElement(
    container.querySelector<HTMLAnchorElement>(
      '.chat-proposal-option-description a',
    ),
  )
  const copyButton = requireElement(
    container.querySelector<HTMLButtonElement>(
      '.chat-proposal-option-description .syntax-code-block-copy-button',
    ),
  )
  link.addEventListener('click', (event) => {
    event.preventDefault()
  })

  const selected = () =>
    Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (input) => input.checked,
    )

  act(() => {
    firstDescription.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })
  const afterFirstDescriptionClick = selected()
  act(() => {
    secondDescription.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })
  const afterSecondDescriptionClick = selected()
  act(() => {
    link.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })
  act(() => {
    copyButton.dispatchEvent(
      new MouseEvent('click', { bubbles: true, cancelable: true }),
    )
  })

  const snapshot = () => ({
    afterFirstDescriptionClick,
    afterSecondDescriptionClick,
    afterLinkClick: selected(),
    afterCopyClick: selected(),
  })

  expect(snapshot()).toEqual({
    afterFirstDescriptionClick: [true, false],
    afterSecondDescriptionClick: [false, true],
    afterLinkClick: [false, true],
    afterCopyClick: [false, true],
  })
})

it('keeps a proposal choice in its own session when labels share a sequence number', async () => {
  container.className = 'conversation-scroll'
  container.style.cssText = 'width: 420px; height: 260px; overflow-y: auto'
  renderCards([
    props({ sessionId: 'session-alpha' }),
    props({ sessionId: 'session-beta' }),
  ])
  const cards = Array.from(
    container.querySelectorAll<HTMLElement>('.chat-proposal-card'),
  )
  const firstCard = cards[0]
  const secondCard = cards[1]
  if (firstCard === undefined || secondCard === undefined) {
    throw new Error('Expected two proposal cards')
  }
  const secondLabel = requireElement(
    secondCard.querySelector<HTMLLabelElement>('.chat-proposal-option-label'),
  )
  const scrollBeforeSelection = positionCardLabelNearTop(
    firstCard,
    secondLabel,
    container,
  )

  await act(async () => {
    await userEvent.click(secondLabel)
  })
  const scrollAfterClick = container.scrollTop
  const scrollBeforeKeyboard = container.scrollTop
  act(() => {
    requireElement(
      secondCard.querySelector<HTMLInputElement>('.chat-proposal-option input'),
    ).blur()
  })
  dispatchKey(window, '2')

  const snapshot = () => ({
    scrollBeforeSelection,
    scrollAfterClick,
    scrollBeforeKeyboard,
    scrollAfterKeyboard: container.scrollTop,
    selectedChoices: cards.map((card) =>
      Array.from(
        card.querySelectorAll<HTMLInputElement>('.chat-proposal-option input'),
        (input) => input.checked,
      ),
    ),
    commentLabelsTargetOwnTextarea: cards.map((card) => {
      const commentLabel = requireElement(
        card.querySelector<HTMLLabelElement>('.chat-proposal-comment-label'),
      )
      const comment = requireElement(
        card.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
      )
      return commentLabel.control === comment
    }),
  })
  expect(snapshot()).toEqual({
    scrollBeforeSelection,
    scrollAfterClick: scrollBeforeSelection,
    scrollBeforeKeyboard: scrollBeforeSelection,
    scrollAfterKeyboard: scrollBeforeSelection,
    selectedChoices: [
      [false, false],
      [false, true],
    ],
    commentLabelsTargetOwnTextarea: [true, true],
  })
})

it('keeps focus and scroll on a duplicated proposal when its later choice is selected', async () => {
  container.className = 'conversation-scroll'
  container.style.cssText = 'width: 420px; height: 260px; overflow-y: auto'
  const repeatedProposal = props({ sessionId: 'session-alpha' })
  renderCards([repeatedProposal, repeatedProposal])

  const cards = Array.from(
    container.querySelectorAll<HTMLElement>('.chat-proposal-card'),
  )
  const firstCard = cards[0]
  const secondCard = cards[1]
  if (firstCard === undefined || secondCard === undefined) {
    throw new Error('Expected two proposal cards')
  }
  const secondLabel = requireElement(
    secondCard.querySelector<HTMLLabelElement>('.chat-proposal-option-label'),
  )
  const firstRadio = requireElement(
    firstCard.querySelector<HTMLInputElement>('.chat-proposal-option input'),
  )
  const secondRadio = requireElement(
    secondCard.querySelector<HTMLInputElement>('.chat-proposal-option input'),
  )
  const scrollBeforeSelection = positionCardLabelNearTop(
    firstCard,
    secondLabel,
    container,
  )

  await act(async () => {
    await userEvent.click(secondLabel)
  })

  const snapshot = () => ({
    scrollBeforeSelection,
    scrollAfterSelection: container.scrollTop,
    focusStayedOnLaterRadio: document.activeElement === secondRadio,
    focusMovedToFirstRadio: document.activeElement === firstRadio,
  })
  expect(snapshot()).toEqual({
    scrollBeforeSelection,
    scrollAfterSelection: scrollBeforeSelection,
    focusStayedOnLaterRadio: true,
    focusMovedToFirstRadio: false,
  })
})

it('selects a numbered option and sends it with the comment on Command-Enter', async () => {
  const onAnswer = vi.fn<Props['onAnswer']>(() => Promise.resolve(true))
  renderCard(props({ onAnswer }))
  dispatchKey(window, '2')
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  setTextareaValue(comment, 'Keep the earlier prompt short.')
  const submitEvent = dispatchKey(comment, 'Enter', true)
  await act(async () => {
    await Promise.resolve()
  })

  const snapshot = () => ({
    submitPrevented: submitEvent.defaultPrevented,
    answerCalls: onAnswer.mock.calls,
    status: container.querySelector('h2')?.textContent,
    selected: Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (input) => input.checked,
    ),
    disabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-proposal-actions button',
      ),
      (button) => button.disabled,
    ),
    comment: comment.value,
  })

  expect(snapshot()).toEqual({
    submitPrevented: true,
    answerCalls: [[{ choice: 1, comment: 'Keep the earlier prompt short.' }]],
    status: 'Proposal · chose Show the choice earlier',
    selected: [false, true],
    disabled: [true, true],
    comment: 'Keep the earlier prompt short.',
  })
})

it('does not select a proposal option while a web UI session tab is selected', async () => {
  renderCard(props(), true)
  await selectWebUiTab()

  const event = dispatchKey(window, '2')
  const selected = Array.from(
    container.querySelectorAll<HTMLInputElement>('.chat-proposal-option input'),
    (input) => input.checked,
  )

  function actual() {
    return { selected, defaultPrevented: event.defaultPrevented }
  }
  function expected() {
    return { selected: [false, false], defaultPrevented: false }
  }
  expect(actual()).toEqual(expected())
})

it('restores a proposal comment after reload and clears it after sending', async () => {
  const sessionId = crypto.randomUUID()
  const storageKey = `agent-watch-web:card-draft:${JSON.stringify([
    'proposal',
    sessionId,
    7,
    'comment',
  ])}`
  const choiceStorageKey = `agent-watch-web:card-draft:${JSON.stringify([
    'proposal',
    sessionId,
    7,
    'choice',
  ])}`
  const onAnswer = vi.fn<Props['onAnswer']>(() => Promise.resolve(true))
  const cardProps = props({ sessionId, onAnswer })
  renderCard(cardProps)
  dispatchKey(window, '2')

  setTextareaValue(
    requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
    ),
    'Keep the new choice easy to compare.',
  )
  const storedDraftBeforeReload = window.localStorage.getItem(storageKey)
  const storedChoiceBeforeReload = window.localStorage.getItem(choiceStorageKey)
  act(() => {
    root?.unmount()
  })
  root = null
  renderCard(cardProps)

  const restoredComment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  const persistedBeforeSend = restoredComment.value
  const selectedAfterReload = Array.from(
    container.querySelectorAll<HTMLInputElement>('.chat-proposal-option input'),
    (input) => input.checked,
  )
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-proposal-actions button',
      ),
    ).click()
  })
  await act(async () => {
    await Promise.resolve()
  })

  const snapshot = () => ({
    restoredComment: persistedBeforeSend,
    selectedAfterReload,
    answerCalls: onAnswer.mock.calls,
    storedDraftBeforeReload,
    storedChoiceBeforeReload,
    storedDraft: window.localStorage.getItem(storageKey),
    storedChoiceDraft: window.localStorage.getItem(choiceStorageKey),
  })

  expect(snapshot()).toEqual({
    restoredComment: 'Keep the new choice easy to compare.',
    selectedAfterReload: [false, true],
    answerCalls: [
      [{ choice: 1, comment: 'Keep the new choice easy to compare.' }],
    ],
    storedDraftBeforeReload: 'Keep the new choice easy to compare.',
    storedChoiceBeforeReload: `${JSON.stringify([
      cardProps.title,
      cardProps.summary,
      cardProps.options,
    ])}:1`,
    storedDraft: null,
    storedChoiceDraft: null,
  })
})

it('keeps proposal comments after an unsuccessful answer and reload', async () => {
  const sessionId = crypto.randomUUID()
  const storageKey = `agent-watch-web:card-draft:${JSON.stringify([
    'proposal',
    sessionId,
    7,
    'comment',
  ])}`
  const onAnswer = vi.fn<Props['onAnswer']>(() => Promise.resolve(false))
  const cardProps = props({ sessionId, onAnswer })
  renderCard(cardProps)
  dispatchKey(window, '1')
  setTextareaValue(
    requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
    ),
    'Keep this note until the request succeeds.',
  )
  await act(async () => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-proposal-actions button',
      ),
    ).click()
    await Promise.resolve()
  })
  const storedDraftAfterFailure = window.localStorage.getItem(storageKey)
  act(() => {
    root?.unmount()
  })
  root = null
  renderCard(cardProps)

  const snapshot = () => ({
    answerCalls: onAnswer.mock.calls,
    restoredComment: requireElement(
      container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
    ).value,
    storedDraftAfterFailure,
    storedDraftAfterReload: window.localStorage.getItem(storageKey),
  })

  expect(snapshot()).toEqual({
    answerCalls: [
      [{ choice: 0, comment: 'Keep this note until the request succeeds.' }],
    ],
    restoredComment: 'Keep this note until the request succeeds.',
    storedDraftAfterFailure: 'Keep this note until the request succeeds.',
    storedDraftAfterReload: 'Keep this note until the request succeeds.',
  })
})

it('does not send Command-Enter when no choice is selected', () => {
  const onAnswer = vi.fn(() => Promise.resolve(true))
  renderCard(props({ onAnswer, defaultComment: 'Add a simpler option.' }))
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  const submitEvent = dispatchKey(comment, 'Enter', true)

  const snapshot = () => ({
    submitPrevented: submitEvent.defaultPrevented,
    answerCalls: onAnswer.mock.calls,
    status: container.querySelector('h2')?.textContent,
  })
  expect(snapshot()).toEqual({
    submitPrevented: false,
    answerCalls: [],
    status: 'Proposal · waiting for your choice',
  })
})

it('does not send Command-Enter from an input outside the proposal card', () => {
  const onAnswer = vi.fn(() => Promise.resolve(true))
  renderCard(props({ onAnswer, defaultChoice: 1 }))
  const externalInput = document.createElement('input')
  document.body.append(externalInput)
  const submitEvent = dispatchKey(externalInput, 'Enter', true)
  externalInput.remove()

  const snapshot = () => ({
    submitPrevented: submitEvent.defaultPrevented,
    answerCalls: onAnswer.mock.calls,
    status: container.querySelector('h2')?.textContent,
  })
  expect(snapshot()).toEqual({
    submitPrevented: false,
    answerCalls: [],
    status: 'Proposal · waiting for your choice',
  })
})

it('sends Command-Enter to the proposal card containing the comment field', async () => {
  const firstAnswer = vi.fn(() => Promise.resolve(true))
  const secondAnswer = vi.fn(() => Promise.resolve(true))
  renderCards([
    props({ defaultChoice: 0, onAnswer: firstAnswer }),
    props({ seq: 8, defaultChoice: 1, onAnswer: secondAnswer }),
  ])
  const commentFields = container.querySelectorAll<HTMLTextAreaElement>(
    '.chat-proposal-comment',
  )
  const submitEvent = dispatchKey(commentFields[1] ?? window, 'Enter', true)
  await act(async () => {
    await Promise.resolve()
  })

  const snapshot = () => ({
    submitPrevented: submitEvent.defaultPrevented,
    firstCalls: firstAnswer.mock.calls,
    secondCalls: secondAnswer.mock.calls,
    statuses: Array.from(
      container.querySelectorAll('.chat-proposal-card h2'),
      (heading) => heading.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    submitPrevented: true,
    firstCalls: [],
    secondCalls: [[{ choice: 1, comment: null }]],
    statuses: [
      'Proposal · waiting for your choice',
      'Proposal · chose Show the choice earlier',
    ],
  })
})

it('asks for another option with a null choice and an optional comment', async () => {
  const onAnswer = vi.fn(() => Promise.resolve(true))
  renderCard(props({ onAnswer, defaultComment: 'Add a simpler alternative.' }))
  act(() => {
    requireElement(
      container.querySelector<HTMLButtonElement>(
        '.chat-proposal-actions button:last-child',
      ),
    ).click()
  })
  await act(async () => {
    await Promise.resolve()
  })

  const snapshot = () => ({
    answerCalls: onAnswer.mock.calls,
    status: container.querySelector('h2')?.textContent,
    optionsDisabled: Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (input) => input.disabled,
    ),
  })
  expect(snapshot()).toEqual({
    answerCalls: [[{ choice: null, comment: 'Add a simpler alternative.' }]],
    status: 'Proposal · asked for another option',
    optionsDisabled: [true, true],
  })
})

it('previews and sends an image pasted into the proposal comment', async () => {
  let resolveAnswer: (succeeded: boolean) => void = () => undefined
  const answerResult = new Promise<boolean>((resolve) => {
    resolveAnswer = resolve
  })
  let notifyAnswerCalled: () => void = () => undefined
  const answerCalled = new Promise<void>((resolve) => {
    notifyAnswerCalled = resolve
  })
  const onAnswer = vi.fn<Props['onAnswer']>(() => {
    notifyAnswerCalled()
    return answerResult
  })
  const sessionId = crypto.randomUUID()
  renderCard(props({ sessionId, defaultChoice: 0, onAnswer }))
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  await pasteImage(
    comment,
    new File(['image'], 'screen.png', { type: 'image/png' }),
  )

  const previewBeforeSend = container
    .querySelector<HTMLImageElement>('.attachment-preview-item img')
    ?.getAttribute('src')
  const chooseButton = requireElement(
    container.querySelector<HTMLButtonElement>('.chat-proposal-actions button'),
  )
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 100))
  })
  expect(chooseButton.disabled).toBe(false)
  await act(async () => {
    chooseButton.click()
    await answerCalled
  })
  const canRemoveWhileSending =
    container.querySelector('[aria-label="Remove screen.png"]') !== null
  await act(async () => {
    resolveAnswer(true)
    await answerResult
  })

  const snapshot = () => ({
    previewBeforeSend,
    canRemoveWhileSending,
    answerCalls: onAnswer.mock.calls,
    sentAttachments: onAnswer.mock.calls[0]?.[1],
    completedPreview: container
      .querySelector<HTMLImageElement>('.attachment-preview-item img')
      ?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({
    previewBeforeSend: 'blob:proposal-image',
    canRemoveWhileSending: false,
    answerCalls: [
      [
        { choice: 0, comment: null },
        [
          {
            name: 'screen.png',
            mimeType: 'image/png',
            size: 5,
            data: 'aW1hZ2U=',
          },
        ],
      ],
    ],
    sentAttachments: [
      {
        name: 'screen.png',
        mimeType: 'image/png',
        size: 5,
        data: 'aW1hZ2U=',
      },
    ],
    completedPreview: 'blob:proposal-image',
  })
})

it('attaches dropped images to the proposal comment without bubbling to the conversation', async () => {
  renderCard(props())
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  const conversationDrop = vi.fn()
  document.body.addEventListener('drop', conversationDrop)
  const drop = await dropImage(
    comment,
    new File(['image'], 'dropped.png', { type: 'image/png' }),
  )
  document.body.removeEventListener('drop', conversationDrop)

  const snapshot = () => ({
    dropPrevented: drop.defaultPrevented,
    conversationDropCalls: conversationDrop.mock.calls,
    attachmentNames: Array.from(
      container.querySelectorAll('.attachment-preview-item span'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    dropPrevented: true,
    conversationDropCalls: [],
    attachmentNames: ['dropped.png'],
  })
})

it('lets the conversation handle drops over an answered-elsewhere proposal comment', async () => {
  renderCard(props({ resolved: true }))
  const comment = requireElement(
    container.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
  )
  const conversationDrops: string[] = []
  const onConversationDrop = () => conversationDrops.push('drop')
  document.body.addEventListener('drop', onConversationDrop)
  const drop = await dropImage(
    comment,
    new File(['image'], 'dropped.png', { type: 'image/png' }),
  )
  document.body.removeEventListener('drop', onConversationDrop)

  const snapshot = () => ({
    dropPrevented: drop.defaultPrevented,
    conversationDrops,
  })
  expect(snapshot()).toEqual({
    dropPrevented: false,
    conversationDrops: ['drop'],
  })
})

it('disables choices when the proposal was answered elsewhere', () => {
  renderCard(props({ resolved: true }))

  const snapshot = () => ({
    status: container.querySelector('h2')?.textContent,
    optionsDisabled: Array.from(
      container.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (input) => input.disabled,
    ),
    buttonsDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.chat-proposal-actions button',
      ),
      (button) => button.disabled,
    ),
    commentDisabled: container.querySelector<HTMLTextAreaElement>(
      '.chat-proposal-comment',
    )?.disabled,
  })

  expect(snapshot()).toEqual({
    status: 'Proposal · answered elsewhere',
    optionsDisabled: [true, true],
    buttonsDisabled: [true, true],
    commentDisabled: true,
  })
})

it('shows only the heading and title for a withdrawn proposal', () => {
  const title = 'When should the setting take effect?'
  renderCard(props({ title, resolved: true, resolution: 'withdrawn' }))

  const snapshot = () => ({
    label: container.querySelector('article')?.getAttribute('aria-label'),
    headings: Array.from(
      container.querySelectorAll('h2, h3'),
      (heading) => heading.textContent,
    ),
    children: Array.from(
      container.querySelector('article')?.children ?? [],
      (child) => child.tagName,
    ),
    options: container.querySelectorAll('.chat-proposal-option').length,
    comment:
      container.querySelector('.chat-proposal-comment')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    label: 'Proposal, withdrawn',
    headings: ['Proposal · withdrawn', title],
    children: ['H2', 'H3'],
    options: 0,
    comment: null,
  })
})

it('shows the session end time in a withdrawn proposal heading', () => {
  const title = 'When should the setting take effect?'
  renderCard(
    props({
      title,
      resolved: true,
      resolution: 'withdrawn',
      sessionEndedAt: new Date(2026, 10, 21, 14, 32).toISOString(),
      now: new Date(2026, 10, 21),
    }),
  )

  const snapshot = () => {
    const note = container.querySelector<HTMLElement>(
      '.chat-withdrawn-card-note',
    )
    return {
      label: container.querySelector('article')?.getAttribute('aria-label'),
      headings: Array.from(
        container.querySelectorAll('h2, h3'),
        (heading) => heading.textContent,
      ),
      lightText: note?.textContent,
      lightWeight: note === null ? null : getComputedStyle(note).fontWeight,
      buttonCount: container.querySelectorAll('button').length,
    }
  }

  expect(snapshot()).toEqual({
    label: 'Proposal, withdrawn',
    headings: ['Proposal · withdrawn · session ended 14:32', title],
    lightText: ' · session ended 14:32',
    lightWeight: '400',
    buttonCount: 0,
  })
})
