import '#components/syntax-code-block.css'
import '#components/command-code.css'

import { Ban, Check, LoaderCircle, Play, X } from 'lucide-react'
import type { ComponentProps } from 'react'

import type { CodeBlockRunState } from '#components/code-block-toolbar'

type CommandCodeProps = Omit<ComponentProps<'button'>, 'children'> & {
  // The code as written, including a `! ` or `$ ` marker if it has one.
  code: string
  state: CodeBlockRunState
}

// Every icon has the same size, so that no state changes the length of the
// sentence or where it wraps.
function describe(state: CodeBlockRunState) {
  switch (state.status) {
    case 'running':
    case 'cancelling':
      return { Icon: LoaderCircle, label: 'running' }
    case 'cancelled':
      return { Icon: Ban, label: 'cancelled' }
    case 'succeeded':
      return { Icon: Check, label: 'ran' }
    case 'failed':
      return { Icon: X, label: `exit ${String(state.exitCode)}` }
    case 'timedOut':
      return { Icon: X, label: 'timed out' }
    default:
      return { Icon: Play, label: 'run' }
  }
}

/** A command in a sentence, pressed as a whole. */
export function CommandCode({ code, state, ...props }: CommandCodeProps) {
  const { Icon, label } = describe(state)
  return (
    <button
      {...props}
      type="button"
      className="command-code"
      aria-label={`${code}, ${label}`}
      data-status={state.status === 'cancelling' ? 'running' : state.status}
    >
      {code}
      <Icon size={11} aria-hidden="true" />
    </button>
  )
}
