import { useEffect } from 'react'
import type { Options } from 'react-markdown'

import type { TodoTarget } from '#command-runs'
import {
  codeBlockCommands,
  codeLanguage,
  inlineCommand,
  markedCommands,
} from '#components/code-block-commands'
import {
  currentShellCommands,
  loadShellCommands,
} from '#components/shell-commands'

type HastNode = {
  type: string
  tagName?: string
  value?: string
  properties?: { className?: string[] }
  children?: HastNode[]
}

type BodyCode = {
  code: string
  block: boolean
  language: string | undefined
}

// Reads the tree that is rendered, so that it has the code of closed `<details>`.
function findCodes(node: HastNode, block: boolean): BodyCode[] {
  // Nothing in a link can be run.
  if (node.tagName === 'a') return []
  const children = node.children ?? []
  if (node.tagName !== 'code') {
    return children.flatMap((child) => findCodes(child, node.tagName === 'pre'))
  }
  const code = children.length === 1 ? children[0]?.value : undefined
  if (code === undefined) return []
  const language = codeLanguage(node.properties?.className)
  return [{ code, block, language }]
}

function rehypeCollectCodes(codes: BodyCode[]) {
  return (tree: HastNode) => {
    codes.splice(0, codes.length, ...findCodes(tree, false))
  }
}

const hasCommands = (commands: string[]) => commands.length > 0

const asCommands = (command: string | null) =>
  command === null ? [] : [command]

// The commands of each Run button that all have to succeed. Explanations often
// have buttons of their own, so marked commands come first, then code blocks.
function requiredCommands(
  codes: readonly BodyCode[],
  shellCommands: ReadonlySet<string> | null,
): string[][] {
  const blocks = codes.filter(({ block }) => block)
  const inline = codes.filter(({ block }) => !block)
  const markedBlocks = blocks.map(({ code }) =>
    markedCommands(code.split(/\r?\n/)),
  )
  // A block with marked lines but no button still asks for something, which
  // running the other commands would not do.
  if (markedBlocks.some((commands) => commands?.length === 0)) return []
  const marked = [
    ...markedBlocks.map((commands) => commands ?? []),
    // Without the list of the shell, only marked inline code is a command.
    ...inline.map(({ code }) => asCommands(inlineCommand(code, null))),
  ].filter(hasCommands)
  if (marked.length > 0) return marked
  // Without the list, a block without a language may turn out to be a button.
  if (
    shellCommands === null &&
    blocks.some(({ language }) => language === undefined)
  ) {
    return []
  }
  const fromBlocks = blocks
    .map(({ code, language }) =>
      codeBlockCommands(code, language, shellCommands),
    )
    .filter(hasCommands)
  if (fromBlocks.length > 0) return fromBlocks
  return inline
    .map(({ code }) => asCommands(inlineCommand(code, shellCommands)))
    .filter(hasCommands)
}

/**
 * What the body of a to-do adds to its rendering, so that running its commands
 * can complete the to-do. `seq` is undefined for any other text.
 */
export function useTodoCommands(seq: number | undefined): {
  rehypePlugins: NonNullable<Options['rehypePlugins']>
  todo: (() => TodoTarget | undefined) | undefined
} {
  // Filled as the body renders, and read when Run is pressed.
  const codes: BodyCode[] = []
  useEffect(() => {
    // A block in a closed `<details>` does not read the list by itself.
    if (codes.some(({ block, language }) => block && language === undefined)) {
      loadShellCommands()
    }
  })
  if (seq === undefined) return { rehypePlugins: [], todo: undefined }
  return {
    rehypePlugins: [[rehypeCollectCodes, codes]],
    todo: () => {
      const required = requiredCommands(codes, currentShellCommands())
      return required.length === 0
        ? undefined
        : { seq, requiredCommands: required }
    },
  }
}
