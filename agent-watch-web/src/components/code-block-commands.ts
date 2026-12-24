const SHELL_LANGUAGES: ReadonlySet<string> = new Set([
  'sh',
  'bash',
  'zsh',
  'shell',
  'console',
])

// An odd number of trailing backslashes continues the command on the next line.
const CONTINUES = /(?<!\\)(?:\\\\)*\\$/

// Finds heredocs. The alternatives before the last one only skip text where
// `<<` does not start one.
const HEREDOC =
  /\\.|\$'(?:\\.|[^'\\])*'|'[^']*'|"(?:\\.|[^"\\])*"|\(\(.*?\)\)|(?<![^\s;|&()])#.*|<<<|<<(-?)[ \t]*(?:'([^']*)'|"([^"]*)"|\\?([A-Za-z_][^\s;|&<>()'"`\\]*))/g

// The start of a line that closes a command substitution.
const CLOSING = /^\s*\)"?/

const ASSIGNMENT = /^[A-Za-z_]\w*=(?:"[^"]*"|'[^']*'|[^\s"'])*\s*/

/** The language of a `code` element, from its class names. */
export function codeLanguage(
  className: string | readonly string[] | undefined,
): string | undefined {
  return [className ?? []]
    .flat()
    .join(' ')
    .match(/(?:^|\s)language-([\w-]+)/)?.[1]
}

function isBlankOrComment(line: string): boolean {
  const text = line.trim()
  return text === '' || text.startsWith('#')
}

/**
 * The lines after `lines[end]` that the heredocs of `source` take, or null when
 * one of them has no end.
 */
function heredocBodies(
  lines: readonly string[],
  end: number,
  source: string,
): string[] | null {
  let index = end
  for (const [, dash, single, double, bare] of source.matchAll(HEREDOC)) {
    const delimiter = single ?? double ?? bare
    if (delimiter === undefined) continue
    let closed = false
    while (!closed && index + 1 < lines.length) {
      index += 1
      const body = lines[index] ?? ''
      closed = (dash === '-' ? body.replace(/^\t+/, '') : body) === delimiter
    }
    if (!closed) return null
  }
  return lines.slice(end + 1, index + 1)
}

/** The commands of the marked lines, or null when no line is marked. */
export function markedCommands(lines: readonly string[]): string[] | null {
  const commands: string[] = []
  let marked = false
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index] ?? ''
    if (!line.startsWith('! ') && !line.startsWith('$ ')) continue
    marked = true
    const command: string[] = []
    let last = line.slice(2).trim()
    for (;;) {
      const start = command.length
      command.push(last)
      while (CONTINUES.test(last) && index + 1 < lines.length) {
        index += 1
        last = lines[index] ?? ''
        command.push(last)
      }
      // The quote of `)"` would otherwise pair with a later one and hide `<<`.
      const source = command.slice(start).join('\n').replace(CLOSING, '')
      const bodies = heredocBodies(lines, index, source)
      // Running a heredoc without its end would write less than it says.
      if (bodies === null) return []
      command.push(...bodies)
      index += bodies.length
      // `"$(cat <<EOF` is closed only after the end of the body.
      if (bodies.length === 0 || !CLOSING.test(lines[index + 1] ?? '')) break
      index += 1
      last = lines[index] ?? ''
    }
    if (!isBlankOrComment(command[0] ?? '')) commands.push(command.join('\n'))
  }
  return marked ? commands : null
}

// The first word of a line after its assignments, and what follows it.
function splitCommand(line: string) {
  let rest = line.trim()
  while (ASSIGNMENT.test(rest)) rest = rest.replace(ASSIGNMENT, '')
  const word = rest.split(/[\s;|&<>]/, 1)[0] ?? ''
  return { word, after: rest.slice(word.length) }
}

function isCommand(word: string, shellCommands: ReadonlySet<string>): boolean {
  // A path with a colon is a location in a file, such as `./src/a.ts:12`.
  if (/^(?:\.\.?|~)\//.test(word)) return !word.includes(':')
  return shellCommands.has(word)
}

/** The script of a command result message without the `$ ` before each command. */
export function stripCommandPrompts(lines: readonly string[]): string {
  const script: string[] = []
  for (let index = 0; index < lines.length; index += 1) {
    const line = (lines[index] ?? '').replace(/^\$ /, '')
    // A heredoc may write lines that start with `$ ` of their own.
    const bodies = heredocBodies(lines, index, line) ?? []
    script.push(line, ...bodies)
    index += bodies.length
  }
  return script.join('\n')
}

/**
 * The command inline code of a message can run, or null. `shellCommands` is
 * null until the list of the commands of the shell has been read.
 */
export function inlineCommand(
  code: string,
  shellCommands: ReadonlySet<string> | null,
): string | null {
  if (code.startsWith('! ') || code.startsWith('$ ')) {
    return code.slice(2).trim() || null
  }
  if (shellCommands === null) return null
  const command = code.trim()
  const { word, after } = splitCommand(command)
  // A command without arguments is more often a name than something to run.
  return /^\s+\S/.test(after) && isCommand(word, shellCommands) ? command : null
}

/**
 * The commands a code block of a message can run, or none. `shellCommands` is
 * null until the list of the commands of the shell has been read.
 */
export function codeBlockCommands(
  code: string,
  language: string | undefined,
  shellCommands: ReadonlySet<string> | null,
): string[] {
  const lines = code.split(/\r?\n/)
  const marked = markedCommands(lines)
  if (marked !== null) return marked

  const first = lines.find((line) => !isBlankOrComment(line))
  if (first === undefined) return []
  const runnable =
    language === undefined
      ? shellCommands !== null &&
        isCommand(splitCommand(first).word, shellCommands)
      : SHELL_LANGUAGES.has(language)
  return runnable ? [lines.join('\n').trimEnd()] : []
}
