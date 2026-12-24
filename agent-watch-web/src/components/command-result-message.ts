import { stripCommandPrompts } from '#components/code-block-commands'
import type { ChatItem, UserContentPart } from '#types'

export type CommandOutputStart = () => number
export type CommandOutputRefresh = (
  commands: readonly string[],
  startIndex: number | null,
) => Promise<number | null> | number | null | undefined

export type CommandResultData = {
  status: 'succeeded' | 'failed' | 'cancelled' | 'timedOut'
  exitCode?: number
  cwd: string
  command: string
  output: string
}

// The fence is longer than any run of backticks inside, so it first recurs
// where the block ends. The body must not reach a later fence of the message.
const block = (label: string) =>
  `\\n\\n${label}:\\n(?<${label}Fence>\`{3,})[^\`\\n]*\\n(?<${label}>(?:(?!\\n\\k<${label}Fence>)[\\s\\S])*?)\\n\\k<${label}Fence>`

// Commands have no time limit, but conversations keep results that report a
// timeout, and results with stdout and stderr in separate blocks.
const COMMAND_RESULT = new RegExp(
  '^Command (?:exited with code (?<exitCode>\\d+)|(?<cancelled>cancelled)|timed out after \\d+ (?:minutes|seconds)) in (?<cwd>.+)\\.' +
    block('Command') +
    `(?:${block('Output')}|${block('stdout')}${block('stderr')})\\s*$`,
)

function resultStatus(
  exitCode: number | undefined,
  cancelled: boolean,
): CommandResultData['status'] {
  if (exitCode === undefined) return cancelled ? 'cancelled' : 'timedOut'
  return exitCode === 0 ? 'succeeded' : 'failed'
}

/** What the message that reports the result of a command says, or null. */
export function parseCommandResult(text: string): CommandResultData | null {
  const groups: Partial<Record<string, string>> | undefined =
    COMMAND_RESULT.exec(text)?.groups
  if (groups === undefined) return null
  const { cwd = '', Command: command = '', stdout, stderr } = groups
  const exitCode =
    groups['exitCode'] === undefined ? undefined : Number(groups['exitCode'])
  const streams = [stdout, stderr]
    .flatMap((stream) =>
      stream === undefined || stream === '(empty)'
        ? []
        : [stream.replace(/\n$/, '')],
    )
    .join('\n')
  return {
    status: resultStatus(exitCode, groups['cancelled'] !== undefined),
    ...(exitCode === undefined ? {} : { exitCode }),
    cwd,
    command: stripCommandPrompts(command.split('\n')),
    output: groups['Output'] ?? (streams || '(empty)'),
  }
}

type UserMessage = Extract<
  ChatItem,
  { type: 'user' | 'queued_user' | 'user_with_content' }
>

function commandResultText(message: ChatItem): string | null {
  if (
    message.type !== 'user' &&
    message.type !== 'queued_user' &&
    message.type !== 'user_with_content'
  ) {
    return null
  }

  const content: UserContentPart[] =
    message.type === 'user'
      ? [{ type: 'text', text: message.text }]
      : message.content
  const text = content
    .filter(
      (part): part is Extract<UserContentPart, { type: 'text' }> =>
        part.type === 'text',
    )
    .map((part) => part.text)
    .join('\n')

  return parseCommandResult(text) === null ? null : text
}

export function commandResultMatchesCommands(
  message: ChatItem,
  commands: readonly string[],
): message is UserMessage {
  const text = commandResultText(message)
  return (
    text !== null && commands.every((command) => text.includes(`$ ${command}`))
  )
}
