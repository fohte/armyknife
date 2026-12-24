import { expect, it } from 'vitest'

import { parseCommandResult } from '#components/command-result-message'

const lines = (...text: string[]) => text.join('\n')

const message = (status: string, command: string, output: string) =>
  lines(
    `Command ${status} in ~/src/example.`,
    '',
    'Command:',
    '```',
    command,
    '```',
    '',
    output,
  )

const block = (label: string, content: string, fence = '```') =>
  lines(`${label}:`, fence, content, fence)

// Puts the paragraph after the first line of a result.
const withTodo = (paragraph: string, text: string) =>
  text.replace('\n\n', `\n\n${paragraph}\n\n`)

it.each([
  {
    name: 'a successful command',
    text: message(
      'exited with code 0',
      '$ printf safe',
      block('Output', 'safe'),
    ),
    expected: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example',
      command: 'printf safe',
      output: 'safe',
    },
  },
  {
    name: 'several commands run at once',
    text: message(
      'exited with code 2',
      lines('$ printf first', '$ printf second'),
      block('Output', 'firstsecond'),
    ),
    expected: {
      status: 'failed',
      exitCode: 2,
      cwd: '~/src/example',
      command: lines('printf first', 'printf second'),
      output: 'firstsecond',
    },
  },
  {
    name: 'a script whose heredoc writes a prompt',
    text: message(
      'exited with code 0',
      lines("$ cat <<'EOF' > notes.md", '$ make', 'EOF', 'wc -l notes.md'),
      block('Output', '1 notes.md'),
    ),
    expected: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example',
      command: lines(
        "cat <<'EOF' > notes.md",
        '$ make',
        'EOF',
        'wc -l notes.md',
      ),
      output: '1 notes.md',
    },
  },
  {
    name: 'output that holds a code block',
    text: message(
      'exited with code 0',
      '$ cat README.md',
      block('Output', lines('```sh', 'make', '```'), '````'),
    ),
    expected: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example',
      command: 'cat README.md',
      output: lines('```sh', 'make', '```'),
    },
  },
  {
    name: 'a cancellation without output',
    text: message('cancelled', '$ sleep 60', block('Output', '(empty)')),
    expected: {
      status: 'cancelled',
      cwd: '~/src/example',
      command: 'sleep 60',
      output: '(empty)',
    },
  },
  {
    name: 'a timeout with separate stdout and stderr',
    text: message(
      'timed out after 10 minutes',
      '$ make',
      lines(block('stdout', 'built\n'), '', block('stderr', 'warning')),
    ),
    expected: {
      status: 'timedOut',
      cwd: '~/src/example',
      command: 'make',
      output: lines('built', 'warning'),
    },
  },
  {
    name: 'an empty stdout with a non-empty stderr',
    text: message(
      'timed out after 30 seconds',
      '$ make',
      lines(block('stdout', '(empty)'), '', block('stderr', 'warning')),
    ),
    expected: {
      status: 'timedOut',
      cwd: '~/src/example',
      command: 'make',
      output: 'warning',
    },
  },
  {
    name: 'an empty stdout and stderr',
    text: message(
      'exited with code 0',
      '$ true',
      lines(block('stdout', '(empty)'), '', block('stderr', '(empty)')),
    ),
    expected: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example',
      command: 'true',
      output: '(empty)',
    },
  },
  {
    name: 'output without a code block',
    text: message('exited with code 0', '$ true', 'Output:\nsample'),
    expected: null,
  },
  {
    name: 'text after the output',
    text: message(
      'exited with code 0',
      '$ true',
      lines(block('Output', 'sample'), '', 'Why did this happen?'),
    ),
    expected: null,
  },
  {
    name: 'text and a code block after the output',
    text: message(
      'exited with code 0',
      '$ true',
      lines(
        block('Output', 'sample'),
        '',
        'Why did this happen?',
        '',
        '```',
        'quoted',
        '```',
      ),
    ),
    expected: null,
  },
  {
    name: 'two results in a row',
    text: lines(
      message('exited with code 0', '$ true', block('Output', 'sample')),
      '',
      message('exited with code 1', '$ false', block('Output', 'sample')),
    ),
    expected: null,
  },
  {
    name: 'output that names a to-do',
    text: message(
      'exited with code 0',
      '$ cat notes.md',
      block('Output', 'Run from todo-9, which is now done.'),
    ),
    expected: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example',
      command: 'cat notes.md',
      output: 'Run from todo-9, which is now done.',
    },
  },
  {
    name: 'a paragraph about a to-do that is not one of the server',
    text: withTodo(
      'Run from todo-3, which is broken.',
      message('exited with code 0', '$ true', block('Output', 'sample')),
    ),
    expected: null,
  },
])('reads $name', ({ text, expected }) => {
  expect(parseCommandResult(text)).toEqual(expected)
})

it.each([
  { sentence: 'is now done', state: 'now done' },
  { sentence: 'was already closed', state: 'already closed' },
  {
    sentence: 'is still open: other commands in it have not succeeded yet',
    state: 'still open, other commands have not succeeded yet',
  },
  { sentence: 'is still open', state: 'still open' },
])('reads the to-do of a result which $sentence', ({ sentence, state }) => {
  const text = withTodo(
    `Run from todo-3, which ${sentence}.`,
    message('exited with code 1', '$ false', block('Output', 'sample')),
  )

  expect(parseCommandResult(text)).toEqual({
    todo: { seq: 3, state },
    status: 'failed',
    exitCode: 1,
    cwd: '~/src/example',
    command: 'false',
    output: 'sample',
  })
})
