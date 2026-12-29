import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { renderConversationMessage } from '#components/conversation-message'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { formatMessageTime } from '#components/message-time'
import type { ChatItem, UntilDoneTarget } from '#types'

const localImagePath = '/Users/guest/screenshot.png'
const servedImageSource =
  '/api/sessions/fixture-session/answer-images/fixture-image'

function renderConversationCardMarkup(
  message: ChatItem,
  includeImageSources = true,
) {
  const markup = renderToStaticMarkup(
    <ConversationMessageRow
      actions={null}
      actionsReady={true}
      isMobile={false}
      message={message}
      {...(includeImageSources
        ? { imageSources: { [localImagePath]: servedImageSource } }
        : {})}
      pendingAction={null}
      openInTerminalStatus={null}
      onAction={() => Promise.resolve(true)}
      onOpenInTerminal={() => undefined}
      onSelectSession={() => undefined}
      sessionEngine="claude"
      sessionId="fixture-session"
    />,
  )
  return markup.replace(/_R_[\da-z]+_/g, 'GENERATED_ID')
}

const mappedImageMarkup =
  '<button class="image-lightbox-trigger" type="button" aria-label="Enlarge image"><img class="chat-user-image" src="/api/sessions/fixture-session/answer-images/fixture-image" alt="" loading="lazy" decoding="async"/></button>'
const unavailableImageMarkup =
  '<span class="markdown-image-unavailable">Cannot display: /Users/guest/screenshot.png</span>'

function expectedTodoCardMarkup(imageMarkup: string) {
  return [
    '<article class="chat-todo-card" aria-label="User task" aria-busy="false" data-resolution="pending"><header class="chat-todo-heading"><h2>To-do · pending</h2>',
    '</header><h3><span class="markdown-message markdown-title"><span>Review the draft</span></span></h3>',
    `<div class="collapsible-text chat-todo-detail"><div id="GENERATED_ID" class="collapsible-text__content" data-expanded="false"><div class="markdown-message"><p>${imageMarkup}</p></div></div></div>`,
    '<label class="chat-todo-comment-label" for="GENERATED_ID">Comment (optional)</label><p class="conversation-error" role="status">Browser storage is unavailable. Drafts may not survive a page reload.</p><div class="chat-card-comment-drop-zone"><textarea id="GENERATED_ID" class="chat-todo-comment" rows="2"></textarea></div>',
    '<footer class="chat-todo-footer"><button type="button" tabindex="0" data-slot="button" class="group/button inline-flex shrink-0 items-center justify-center outline-none select-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 aria-invalid:ring-3 aria-invalid:ring-destructive/40 [&amp;_svg]:pointer-events-none [&amp;_svg]:shrink-0 [&amp;_svg:not([class*=&#x27;size-&#x27;])]:size-4 text-muted-foreground hover:text-destructive aw-button aw-button--primary">Mark done</button><button type="button" tabindex="0" data-slot="button" class="group/button inline-flex shrink-0 items-center justify-center outline-none select-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 aria-invalid:ring-3 aria-invalid:ring-destructive/40 [&amp;_svg]:pointer-events-none [&amp;_svg]:shrink-0 [&amp;_svg:not([class*=&#x27;size-&#x27;])]:size-4 text-muted-foreground hover:text-destructive aw-button chat-todo-reject">Reject</button></footer></article>',
  ].join('')
}

const todoMessage: ChatItem = {
  type: 'todo',
  seq: 1,
  title: 'Review the draft',
  detail: `![](${localImagePath})`,
  completed: false,
  resolution: null,
  comment: null,
}

const cardImageCases: {
  name: string
  message: ChatItem
  includeImageSources: boolean
  expectedMarkup: string
}[] = [
  {
    name: 'to-do detail',
    message: todoMessage,
    includeImageSources: true,
    expectedMarkup: expectedTodoCardMarkup(mappedImageMarkup),
  },
  {
    name: 'to-do without an image source',
    message: todoMessage,
    includeImageSources: false,
    expectedMarkup: expectedTodoCardMarkup(unavailableImageMarkup),
  },
  {
    name: 'proposal summary',
    message: {
      type: 'proposal',
      seq: 2,
      title: 'Choose a layout',
      summary: `![](${localImagePath})`,
      options: [],
      answer: null,
      resolved: false,
      resolution: null,
      comment: null,
    },
    includeImageSources: true,
    expectedMarkup: [
      '<article class="chat-proposal-card" aria-label="Proposal" aria-busy="false" data-answerable="true" data-conversation-card-id="[&quot;fixture-session&quot;,&quot;proposal&quot;,2]"><h2>Proposal · waiting for your choice</h2><h3><span class="markdown-message markdown-title"><span>Choose a layout</span></span></h3>',
      '<div class="markdown-message chat-proposal-summary"><p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge image"><img class="chat-user-image" src="/api/sessions/fixture-session/answer-images/fixture-image" alt="" loading="lazy" decoding="async"/></button></p></div><div class="chat-proposal-options" role="radiogroup" aria-label="Proposal options"></div>',
      '<label class="chat-proposal-comment-label" for="proposal-GENERATED_ID-comment">Comment (optional)</label><div class="chat-card-comment-drop-zone"><textarea id="proposal-GENERATED_ID-comment" class="chat-card-comment chat-proposal-comment" rows="2"></textarea></div><p class="conversation-error" role="status">Browser storage is unavailable. Drafts may not survive a page reload.</p>',
      '<footer class="chat-proposal-footer"><div class="chat-proposal-actions"><button type="button" data-disabled="" tabindex="0" disabled="" data-slot="button" class="group/button inline-flex shrink-0 items-center justify-center outline-none select-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 aria-invalid:ring-3 aria-invalid:ring-destructive/40 [&amp;_svg]:pointer-events-none [&amp;_svg]:shrink-0 [&amp;_svg:not([class*=&#x27;size-&#x27;])]:size-4 text-muted-foreground hover:text-destructive aw-button aw-button--primary">Choose</button><button type="button" tabindex="0" data-slot="button" class="group/button inline-flex shrink-0 items-center justify-center outline-none select-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 aria-invalid:ring-3 aria-invalid:ring-destructive/40 [&amp;_svg]:pointer-events-none [&amp;_svg]:shrink-0 [&amp;_svg:not([class*=&#x27;size-&#x27;])]:size-4 text-muted-foreground hover:text-destructive aw-button aw-button--outline">Ask for another option</button></div><span class="chat-proposal-hint">1 / 0 to pick · ⌘↵ to send</span></footer></article>',
    ].join(''),
  },
]

it.each(cardImageCases)(
  'renders the expected image state in a $name card',
  ({ message, includeImageSources, expectedMarkup }) => {
    expect(renderConversationCardMarkup(message, includeImageSources)).toBe(
      expectedMarkup,
    )
  },
)

const untilDoneDividerCases: {
  name: string
  message: ChatItem
  expectedMarkup: string
}[] = [
  {
    name: 'resumed wait',
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Retry uploads after a rate limit was merged · resumed',
      failed: false,
      untilDoneResult: {
        outcome: 'resumed',
        taskId: 'fixture-wait-6817',
        targets: [
          {
            id: 'https://example.test/org/service/pull/6817',
            kind: 'github_pull_request',
            reference: 'https://example.test/org/service/pull/6817',
            title: 'Retry uploads after a rate limit',
            url: 'https://example.test/org/service/pull/6817',
            state: 'resolved',
          },
        ],
        occurredAt: '2030-05-02T10:00:00.000Z',
      },
    },
    expectedMarkup:
      '<div class="chat-event" data-kind="armyknife" data-until-done="true" title="Retry uploads after a rate limit was merged · resumed"><span class="chat-event-text"><a class="chat-event-target" href="https://example.test/org/service/pull/6817" title="https://example.test/org/service/pull/6817"><span class="chat-event-reference">PR #6817</span> Retry uploads after a rate limit</a><span> was merged · resumed</span></span></div>',
  },
  {
    name: 'approved wait',
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Retry uploads after a rate limit was approved · resumed',
      failed: false,
      untilDoneResult: {
        outcome: 'resumed',
        taskId: 'fixture-wait-6817',
        targets: [
          {
            id: 'https://example.test/org/service/pull/6817',
            kind: 'github_pull_request',
            reference: 'approved:https://example.test/org/service/pull/6817',
            title: 'Retry uploads after a rate limit',
            url: 'https://example.test/org/service/pull/6817',
            state: 'resolved',
            condition: 'approved',
          },
        ],
        occurredAt: '2030-05-02T10:00:00.000Z',
      },
    },
    expectedMarkup:
      '<div class="chat-event" data-kind="armyknife" data-until-done="true" title="Retry uploads after a rate limit was approved · resumed"><span class="chat-event-text"><a class="chat-event-target" href="https://example.test/org/service/pull/6817" title="https://example.test/org/service/pull/6817"><span class="chat-event-reference">PR #6817</span> Retry uploads after a rate limit</a><span> was approved · resumed</span></span></div>',
  },
  {
    name: 'failed wait',
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Retry uploads after a rate limit was closed without merging · back in Needs action',
      failed: true,
      untilDoneResult: {
        outcome: 'failed',
        taskId: 'fixture-wait-6817',
        targets: [
          {
            id: 'https://example.test/org/service/pull/6817',
            kind: 'github_pull_request',
            reference: 'https://example.test/org/service/pull/6817',
            title: 'Retry uploads after a rate limit',
            url: 'https://example.test/org/service/pull/6817',
            state: 'failed',
          },
        ],
        occurredAt: '2030-05-02T10:00:00.000Z',
        reason: 'The pull request closed before merging.',
      },
    },
    expectedMarkup:
      '<div class="chat-event" data-failed="true" data-kind="armyknife" data-until-done="true" title="Retry uploads after a rate limit was closed without merging · back in Needs action"><span class="chat-event-text"><a class="chat-event-target" href="https://example.test/org/service/pull/6817" title="https://example.test/org/service/pull/6817"><span class="chat-event-reference">PR #6817</span> Retry uploads after a rate limit</a><span> was closed without merging · back in Needs action</span></span></div>',
  },
  {
    // The other target shares the title, so linking it would point at the wrong pull request.
    name: 'changes requested',
    message: {
      type: 'event',
      kind: 'armyknife',
      text: 'Retry uploads after a rate limit was not approved · changes requested · resumed',
      failed: false,
      untilDoneResult: {
        outcome: 'resumed',
        taskId: 'fixture-wait-6817',
        targets: [
          {
            id: 'https://example.test/org/service/pull/6816',
            kind: 'github_pull_request',
            reference: 'https://example.test/org/service/pull/6816',
            title: 'Retry uploads after a rate limit',
            url: 'https://example.test/org/service/pull/6816',
            state: 'resolved',
          },
          {
            id: 'https://example.test/org/service/pull/6817',
            kind: 'github_pull_request',
            reference: 'https://example.test/org/service/pull/6817',
            title: 'Retry uploads after a rate limit',
            url: 'https://example.test/org/service/pull/6817',
            state: 'resolved',
            condition: 'changes_requested',
          },
        ],
        occurredAt: '2030-05-02T10:00:00.000Z',
      },
    },
    expectedMarkup:
      '<div class="chat-event" data-kind="armyknife" data-until-done="true" title="Retry uploads after a rate limit was not approved · changes requested · resumed"><span class="chat-event-text"><a class="chat-event-target" href="https://example.test/org/service/pull/6817" title="https://example.test/org/service/pull/6817"><span class="chat-event-reference">PR #6817</span> Retry uploads after a rate limit</a><span> was not approved · changes requested · resumed</span></span></div>',
  },
]

it.each(untilDoneDividerCases)(
  'renders the target link for a $name divider',
  ({ message, expectedMarkup }) => {
    expect(renderConversationCardMarkup(message)).toBe(expectedMarkup)
  },
)

function setTarget(
  kind: UntilDoneTarget['kind'],
  url: string,
  title: string,
): UntilDoneTarget {
  return {
    id: url,
    kind,
    reference: url,
    title,
    url,
    state: 'waiting',
  }
}

const pullRequestUrl = 'https://example.test/org/service/pull/12'
const issueUrl = 'https://example.test/org/service/issues/34'
const pullRequestTarget = setTarget(
  'github_pull_request',
  pullRequestUrl,
  'Retry uploads',
)
const pullRequestLink = `<a class="chat-event-target" href="${pullRequestUrl}" title="${pullRequestUrl}"><span class="chat-event-reference">PR #12</span> Retry uploads</a>`
const untitledLink = `<a class="chat-event-target" href="${pullRequestUrl}" title="${pullRequestUrl}"><span class="chat-event-reference">PR #12</span></a>`
const issueTarget = setTarget('github_issue', issueUrl, 'Record retries')
const issueLink = `<a class="chat-event-target" href="${issueUrl}" title="${issueUrl}"><span class="chat-event-reference">issue #34</span> Record retries</a>`
const taskTarget: UntilDoneTarget = {
  id: 'fixture-task-58',
  kind: 'tq_task',
  reference: '58',
  title: 'Announce the release',
  url: null,
  state: 'waiting',
}
const taskLink =
  '<a class="chat-event-target" href="https://tq.fohte.net/tasks/fixture-task-58" title="58"><span class="chat-event-reference">tq-58</span> Announce the release</a>'
const taskTitleLink =
  '<a class="chat-event-target" href="https://tq.fohte.net/tasks/fixture-task-58" title="Announce the release">Announce the release</a>'

it.each([
  { saved: 'task number', reference: '58', link: taskLink },
  { saved: 'internal ID', reference: 'fixture-task-58', link: taskTitleLink },
])(
  'renders the result line of a tq task saved with its $saved',
  ({ reference, link }) => {
    const text = 'Announce the release was completed · resumed'
    const markup = renderConversationCardMarkup({
      type: 'event',
      kind: 'armyknife',
      text,
      failed: false,
      untilDoneResult: {
        outcome: 'resumed',
        taskId: 'fixture-wait-58',
        targets: [{ ...taskTarget, reference, state: 'resolved' }],
        occurredAt: '2030-05-02T10:00:00.000Z',
      },
    })

    expect(markup).toBe(
      `<div class="chat-event" data-kind="armyknife" data-until-done="true" title="${text}"><span class="chat-event-text">${link}<span> was completed · resumed</span></span></div>`,
    )
  },
)

it.each([
  {
    name: 'merge wait saved without a condition',
    targets: [pullRequestTarget],
    expected: `${pullRequestLink} is merged`,
  },
  {
    name: 'approval wait',
    targets: [{ ...pullRequestTarget, condition: 'approved' as const }],
    expected: `${pullRequestLink} is approved`,
  },
  {
    name: 'issue wait',
    targets: [issueTarget],
    expected: `${issueLink} is closed`,
  },
  {
    name: 'tq task wait',
    targets: [taskTarget],
    expected: `${taskLink} is closed`,
  },
  {
    name: 'tq task wait saved with the internal ID',
    targets: [{ ...taskTarget, reference: 'fixture-task-58' }],
    expected: `${taskTitleLink} is closed`,
  },
  {
    name: 'tq task that could not be looked up',
    targets: [
      {
        ...taskTarget,
        reference: 'fixture-task-58',
        title: 'fixture-task-58',
      },
    ],
    expected:
      '<a class="chat-event-target" href="https://tq.fohte.net/tasks/fixture-task-58" title="fixture-task-58"><span class="chat-event-reference">tq fixture-task-58</span></a> is closed',
  },
  {
    name: 'wait on several targets',
    targets: [pullRequestTarget, issueTarget, taskTarget],
    expected: `${pullRequestLink} is merged, ${issueLink} is closed, ${taskLink} is closed`,
  },
  {
    name: 'wait on an empty title',
    targets: [{ ...pullRequestTarget, title: '' }],
    expected: `${untitledLink} is merged`,
  },
  {
    name: 'wait whose title is the URL',
    targets: [{ ...pullRequestTarget, title: pullRequestUrl }],
    expected: `${untitledLink} is merged`,
  },
])('renders the set line of a $name', ({ targets, expected }) => {
  const markup = renderConversationCardMarkup({
    type: 'event',
    kind: 'armyknife',
    text: 'Later until fixture targets',
    failed: false,
    targets,
    setAt: '2030-05-02T10:00:00.000Z',
  })

  expect(markup).toBe(
    `<div class="chat-event" data-kind="armyknife" data-until-done="true"><span class="chat-event-text">Later until ${expected}</span></div>`,
  )
})

it('puts the time of a set line inside its wrapping text', () => {
  const timestamp = '2030-05-02T10:00:00.000Z'
  const markup = renderConversationCardMarkup({
    type: 'event',
    kind: 'armyknife',
    text: 'Later until fixture targets',
    failed: false,
    timestamp,
    targets: [pullRequestTarget],
    setAt: timestamp,
  })

  expect(markup).toBe(
    `<div class="chat-event" data-kind="armyknife" data-until-done="true"><span class="chat-event-text">Later until ${pullRequestLink} is merged<span class="chat-event-time"> · <time dateTime="${timestamp}">${String(formatMessageTime(timestamp))}</time></span></span></div>`,
  )
})

it('renders narration as muted conversation text', () => {
  expect(
    renderToStaticMarkup(
      renderConversationMessage({
        actions: null,
        actionsReady: true,
        isMobile: false,
        message: {
          type: 'narration',
          text: 'I will inspect the fictional request before answering.',
        },
        pendingAction: null,
        openInTerminalStatus: null,
        onAction: () => Promise.resolve(true),
        onOpenInTerminal: () => undefined,
        onSelectSession: () => undefined,
        sessionEngine: 'claude',
      }),
    ),
  ).toBe(
    '<article class="chat-assistant-message chat-narration-message"><div class="message-actions"><div class="markdown-message"><p>I will inspect the fictional request before answering.</p></div></div></article>',
  )
})

it('exposes assistant message IDs for linked-message highlighting', () => {
  const markup = renderToStaticMarkup(
    renderConversationMessage({
      actions: null,
      actionsReady: true,
      isMobile: false,
      message: {
        type: 'assistant',
        id: 'fixture-assistant-message',
        text: 'A sample response.',
      },
      pendingAction: null,
      openInTerminalStatus: null,
      onAction: () => Promise.resolve(true),
      onOpenInTerminal: () => undefined,
      onSelectSession: () => undefined,
      sessionEngine: 'claude',
      sessionId: 'fixture-session',
    }),
  )

  expect(markup.match(/^<article\b[^>]*>/)?.[0]).toEqual(
    '<article class="chat-assistant-message" data-message-id="fixture-assistant-message">',
  )
})

it('renders narration links and code blocks with assistant message controls', () => {
  expect(
    renderToStaticMarkup(
      renderConversationMessage({
        actions: null,
        actionsReady: true,
        isMobile: false,
        message: {
          type: 'narration',
          text: '[the guide](https://example.com/guide)\n\n```sh\n! printf sample\n```',
        },
        pendingAction: null,
        openInTerminalStatus: null,
        onAction: () => Promise.resolve(true),
        onOpenInTerminal: () => undefined,
        onSelectSession: () => undefined,
        sessionEngine: 'claude',
        sessionId: 'fictional-session',
      }),
    ),
  ).toBe(
    [
      '<article class="chat-assistant-message chat-narration-message"><div class="message-actions"><div class="markdown-message"><p><a href="https://example.com/guide" target="_blank" rel="noopener noreferrer">the guide</a></p>',
      '<div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">sh</span><div class="syntax-code-block-actions"><button type="button" class="code-block-run-button"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-play" aria-hidden="true"><path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"></path></svg><strong>Run</strong></button><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="sh"><code class="language-sh">! printf sample',
      '</code></pre></div></div></div></article>',
    ].join(String.fromCharCode(10)),
  )
})

it('renders standalone thinking as a collapsible thought group', () => {
  expect(
    renderToStaticMarkup(
      renderConversationMessage({
        actions: null,
        actionsReady: true,
        isMobile: false,
        message: {
          type: 'thinking',
          text: 'Review the fictional request.',
        },
        pendingAction: null,
        openInTerminalStatus: null,
        onAction: () => Promise.resolve(true),
        onOpenInTerminal: () => undefined,
        onSelectSession: () => undefined,
        sessionEngine: 'claude',
      }),
    ),
  ).toBe(
    '<details class="chat-tool-summary" data-has-operations="true"><summary>Thought ×1</summary><ul class="chat-tool-operations"><li class="chat-tool-thought"><details><summary><span class="chat-tool-name">Thought</span><span class="chat-tool-thought-preview">Review the fictional request.</span><span class="chat-tool-thought-length">29 chars</span></summary><p class="chat-tool-thought-full">Review the fictional request.</p></details></li></ul></details>',
  )
})
