import { describe, expect, it } from 'vitest'

import {
  codeBlockCommands,
  inlineCommand,
} from '#components/code-block-commands'

const SHELL_COMMANDS: ReadonlySet<string> = new Set(['echo', 'make', 'ls'])

const lines = (...values: string[]) => values.join('\n')

describe('codeBlockCommands', () => {
  it.each<{
    name: string
    language: string | undefined
    code: string
    commands: string[]
  }>([
    {
      name: 'runs only the marked lines of any language, one by one',
      language: 'text',
      code: lines('! echo first', 'some output', '$ echo second'),
      commands: ['echo first', 'echo second'],
    },
    {
      name: 'joins the lines continued by a backslash',
      language: undefined,
      code: lines('! echo \\', '  first', '! ls'),
      commands: [lines('echo \\', '  first'), 'ls'],
    },
    {
      name: 'leaves the output between the prompts of a console block',
      language: 'console',
      code: lines('$ ls', 'a.txt', '$ echo done', 'done'),
      commands: ['ls', 'echo done'],
    },
    {
      name: 'keeps the body of a heredoc with its marked line',
      language: undefined,
      code: lines('$ cat <<-"END"', '$ not a command', '\tEND', '$ ls'),
      commands: [lines('cat <<-"END"', '$ not a command', '\tEND'), 'ls'],
    },
    {
      name: 'does not run a marked heredoc without its end',
      language: 'sh',
      code: lines('! ls', '! cat > a.txt <<EOF', 'first'),
      commands: [],
    },
    {
      name: 'does not take a here-string for a heredoc',
      language: 'sh',
      code: lines('! cat <<<word', 'word'),
      commands: ['cat <<<word'],
    },
    {
      name: 'does not take << in quotes, arithmetic or a comment for a heredoc',
      language: undefined,
      code: lines('! echo $((1<<n))', '! rg "<<EOF" src', "! ls # '<<EOF"),
      commands: ['echo $((1<<n))', 'rg "<<EOF" src', "ls # '<<EOF"],
    },
    {
      name: 'keeps the body up to a quoted word with hyphens',
      language: undefined,
      code: lines("! cat > a.conf <<'END-OF-FILE'", 'key', 'END-OF-FILE'),
      commands: [lines("cat > a.conf <<'END-OF-FILE'", 'key', 'END-OF-FILE')],
    },
    {
      name: 'keeps the bodies of two heredocs ending in quoted and bare words',
      language: undefined,
      code: lines('! cat <<"END OF A" <<B-2', 'a', 'END OF A', 'b', 'B-2'),
      commands: [lines('cat <<"END OF A" <<B-2', 'a', 'END OF A', 'b', 'B-2')],
    },
    {
      name: 'keeps the line closing a substitution after a heredoc',
      language: undefined,
      code: lines(
        "! git commit -m \"$(cat <<'EOF'",
        'feat: sample',
        '',
        'body',
        'EOF',
        ')"',
      ),
      commands: [
        lines(
          "git commit -m \"$(cat <<'EOF'",
          'feat: sample',
          '',
          'body',
          'EOF',
          ')"',
        ),
      ],
    },
    {
      name: 'continues from the line closing a substitution to its end only',
      language: undefined,
      code: lines(
        '$ gh pr create --body "$(cat <<EOF',
        'body',
        'EOF',
        '  )" --title sample \\',
        '  --label sample',
        '$ ls',
      ),
      commands: [
        lines(
          'gh pr create --body "$(cat <<EOF',
          'body',
          'EOF',
          '  )" --title sample \\',
          '  --label sample',
        ),
        'ls',
      ],
    },
    {
      name: 'keeps the body of a heredoc started on the closing line',
      language: undefined,
      code: lines(
        '! echo "$(cat <<A',
        'first',
        'A',
        ')" && cat <<B > "b.txt"',
        'second',
        'B',
      ),
      commands: [
        lines(
          'echo "$(cat <<A',
          'first',
          'A',
          ')" && cat <<B > "b.txt"',
          'second',
          'B',
        ),
      ],
    },
    {
      name: 'runs a bash block with a heredoc as one script',
      language: 'bash',
      code: lines('cat <<EOF', 'first', '', 'EOF', ''),
      commands: [lines('cat <<EOF', 'first', '', 'EOF')],
    },
    ...['sh', 'bash', 'zsh', 'shell', 'console'].map((language) => ({
      name: `runs a ${language} block whatever it starts with`,
      language,
      code: 'unlisted --flag',
      commands: ['unlisted --flag'],
    })),
    ...['text', 'powershell', 'json'].map((language) => ({
      name: `does not run a ${language} block`,
      language,
      code: 'echo first',
      commands: [],
    })),
    {
      name: 'runs a block without a language that starts with a command',
      language: undefined,
      code: lines('# build it', '', 'make build', './done'),
      commands: [lines('# build it', '', 'make build', './done')],
    },
    {
      name: 'skips the assignments before a command',
      language: undefined,
      code: 'FOO=1 BAR="a b" make',
      commands: ['FOO=1 BAR="a b" make'],
    },
    ...['./scripts/run.sh', '../run.sh', '~/bin/run'].map((code) => ({
      name: `takes the path ${code} as a command`,
      language: undefined,
      code,
      commands: [code],
    })),
    ...[
      './src/a.ts:12',
      '/usr/bin/env',
      'error: could not compile',
      '2026-01-01 INFO started',
    ].map((code) => ({
      name: `does not run ${code} without a language`,
      language: undefined,
      code,
      commands: [],
    })),
    {
      name: 'does not run blank lines and comments',
      language: 'sh',
      code: lines('# nothing to do', '', '! # nor here'),
      commands: [],
    },
    {
      name: 'does not run a shell block of comments only',
      language: 'bash',
      code: lines('# nothing to do', ''),
      commands: [],
    },
  ])('$name', ({ language, code, commands }) => {
    expect(codeBlockCommands(code, language, SHELL_COMMANDS)).toEqual(commands)
  })

  it.each([
    {
      name: 'a block without a language has no command',
      language: undefined,
      code: 'echo first',
      commands: [],
    },
    {
      name: 'a shell block is run',
      language: 'sh',
      code: 'echo first',
      commands: ['echo first'],
    },
    {
      name: 'a marked line is run',
      language: undefined,
      code: '! echo first',
      commands: ['echo first'],
    },
  ])(
    'before the list of the commands is read, $name',
    ({ language, code, commands }) => {
      expect(codeBlockCommands(code, language, null)).toEqual(commands)
    },
  )
})

describe('inlineCommand', () => {
  const commands: ReadonlySet<string> = new Set(['git', 'make', 'ls'])

  it.each([
    ['! ls', 'ls'],
    ['$ ls', 'ls'],
    ['! sample-tool', 'sample-tool'],
    ['git status', 'git status'],
    ['FOO=1 make build', 'FOO=1 make build'],
    ['./scripts/run.sh --all', './scripts/run.sh --all'],
    ['git', null],
    ['./src/a.ts:12', null],
    ['src/a.ts', null],
    ['useState', null],
    ['foo bar', null],
    ['! ', null],
  ])('reads %j as %j', (code, expected) => {
    expect(inlineCommand(code, commands)).toEqual(expected)
  })

  it('takes only marked code until the list of commands is read', () => {
    expect(
      ['! ls', '$ ls', 'git status'].map((code) => inlineCommand(code, null)),
    ).toEqual(['ls', 'ls', null])
  })
})
