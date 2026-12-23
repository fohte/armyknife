const SHELL_LANGUAGES: ReadonlySet<string> = new Set([
  'sh',
  'bash',
  'zsh',
  'shell',
  'console',
])

// An odd number of trailing backslashes continues the command on the next line.
const CONTINUES = /(?<!\\)(?:\\\\)*\\$/

const ASSIGNMENT = /^[A-Za-z_]\w*=(?:"[^"]*"|'[^']*'|[^\s"'])*\s*/

function isBlankOrComment(line: string): boolean {
  const text = line.trim()
  return text === '' || text.startsWith('#')
}

function markedCommands(lines: readonly string[]): string[] | null {
  const commands: string[] = []
  let marked = false
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index] ?? ''
    if (!line.startsWith('! ') && !line.startsWith('$ ')) continue
    marked = true
    let last = line.slice(2).trim()
    const command = [last]
    while (CONTINUES.test(last) && index + 1 < lines.length) {
      index += 1
      last = lines[index] ?? ''
      command.push(last)
    }
    if (!isBlankOrComment(command[0] ?? '')) commands.push(command.join('\n'))
  }
  return marked ? commands : null
}

function startsWithCommand(
  line: string,
  shellCommands: ReadonlySet<string>,
): boolean {
  let rest = line.trim()
  while (ASSIGNMENT.test(rest)) rest = rest.replace(ASSIGNMENT, '')
  const word = rest.split(/[\s;|&<>]/, 1)[0] ?? ''
  // A path with a colon is a location in a file, such as `./src/a.ts:12`.
  if (/^(?:\.\.?|~)\//.test(word)) return !word.includes(':')
  return shellCommands.has(word)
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
      ? shellCommands !== null && startsWithCommand(first, shellCommands)
      : SHELL_LANGUAGES.has(language)
  return runnable ? [lines.join('\n').trimEnd()] : []
}
