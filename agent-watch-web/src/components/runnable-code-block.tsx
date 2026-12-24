import { codeBlockCommands } from '#components/code-block-commands'
import type { MarkdownComponentContextValue } from '#components/markdown-component-context'
import { useShellCommands } from '#components/shell-commands'
import {
  SyntaxCodeBlock,
  type SyntaxCodeBlockLink,
} from '#components/syntax-code-block'
import { useCommandRun } from '#components/use-command-run'

type RunnableCodeBlockProps = {
  code: string
  language: string | undefined
  links?: SyntaxCodeBlockLink[]
  context: NonNullable<MarkdownComponentContextValue['commandContext']>
}

export function RunnableCodeBlock({
  code,
  language,
  links,
  context,
}: RunnableCodeBlockProps) {
  const shellCommands = useShellCommands(language === undefined)
  const commands = codeBlockCommands(code, language, shellCommands)
  const { state, start, cancel, stop, runButtonRef, cancelButtonRef } =
    useCommandRun({ commands, context })

  return (
    <SyntaxCodeBlock
      code={code}
      language={language ?? 'text'}
      {...(links === undefined ? {} : { links })}
      copyable
      {...(commands.length === 0
        ? {}
        : {
            run: {
              state,
              onRun: start,
              onCancel: cancel,
              onStop: stop,
              runButtonRef,
              cancelButtonRef,
            },
          })}
    />
  )
}
