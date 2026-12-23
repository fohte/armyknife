import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'

import { renderConversationMessage } from '#components/conversation-message'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { ReviewDocumentPreview } from '#components/review-document-preview'
import type { ChatItem, ProposalOption } from '#types'

const TEXT = '```sh\necho sample\n```\n\nRun `! echo inline`.'

const COMMAND_RESULT = `Command exited with code 1 in /workspace/example.

Command:
\`\`\`text
$ echo sample
\`\`\`

stdout:
\`\`\`text
! echo output
\`\`\`

stderr:
\`\`\`text
(empty)
\`\`\``

function countControls(markup: string) {
  return {
    run: markup.split('code-block-run-button').length - 1,
    inline: markup.split('class="command-code"').length - 1,
  }
}

function commandControls(message: ChatItem) {
  const markup = renderToStaticMarkup(
    <MarkdownCommandContextProvider
      sessionId="sample-session"
      sessionTitle="Sample"
    >
      {renderConversationMessage({
        actions: null,
        actionsReady: true,
        isMobile: false,
        message,
        pendingAction: null,
        openInTerminalStatus: null,
        onAction: () => Promise.resolve(true),
        onOpenInTerminal: () => undefined,
        onSelectSession: () => undefined,
        sessionEngine: 'claude',
        sessionId: 'sample-session',
      })}
    </MarkdownCommandContextProvider>,
  )
  return countControls(markup)
}

const todo = {
  type: 'todo',
  seq: 1,
  title: 'Sample task',
  completed: false,
  comment: null,
} as const

const proposal = {
  type: 'proposal',
  seq: 2,
  title: 'Sample proposal',
  options: [] as ProposalOption[],
  resolved: false,
  resolution: null,
} as const

describe('commands in conversation messages', () => {
  it.each<{ name: string; message: ChatItem }>([
    {
      name: 'an assistant message',
      message: { type: 'assistant', text: TEXT },
    },
    { name: 'a narration', message: { type: 'narration', text: TEXT } },
    {
      name: 'a question',
      message: {
        type: 'question',
        questions: [
          { question: TEXT, choices: [], multi_select: false, answer: null },
        ],
      },
    },
    {
      name: 'a proposal',
      message: {
        ...proposal,
        summary: TEXT,
        answer: null,
        comment: null,
      },
    },
    {
      name: 'a to-do',
      message: { ...todo, detail: TEXT, resolution: null },
    },
  ])('can be run from $name', ({ message }) => {
    expect(commandControls(message)).toEqual({ run: 1, inline: 1 })
  })

  it.each<{ name: string; message: ChatItem }>([
    { name: 'a user message', message: { type: 'user', text: TEXT } },
    {
      name: 'the result of a command',
      message: { type: 'user', text: COMMAND_RESULT },
    },
    {
      name: 'a queued user message',
      message: {
        type: 'queued_user',
        content: [{ type: 'text', text: TEXT }],
      },
    },
    {
      name: 'a peer message',
      message: {
        type: 'peer',
        direction: 'from',
        session_id: 'other-session',
        content: [{ type: 'text', text: TEXT }],
      },
    },
    {
      name: 'a subagent report',
      message: {
        type: 'subagent_report',
        agent_id: 'sample-agent',
        agent_name: 'Sample',
        text: TEXT,
      },
    },
    {
      name: 'the comment the user left on a to-do',
      message: {
        ...todo,
        detail: null,
        comment: TEXT,
        resolution: 'completed',
      },
    },
    {
      name: 'the comment the user left on a proposal',
      message: {
        ...proposal,
        summary: null,
        answer: { choice: null, comment: TEXT },
        comment: null,
        resolved: true,
      },
    },
  ])('cannot be run from $name', ({ message }) => {
    expect(commandControls(message)).toEqual({ run: 0, inline: 0 })
  })

  it('cannot be run from the preview of a draft', () => {
    const markup = renderToStaticMarkup(<ReviewDocumentPreview body={TEXT} />)

    expect(countControls(markup)).toEqual({ run: 0, inline: 0 })
  })
})
