import { Tooltip } from '@base-ui/react/tooltip'
import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useRef,
  useState,
} from 'react'

import { inlineCommand } from '#components/code-block-commands'
import { CommandCode } from '#components/command-code'
import { CommandFrame } from '#components/command-frame'
import type { MarkdownComponentContextValue } from '#components/markdown-component-context'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { MobileSheet } from '#components/mobile-sheet'
import { useShellCommands } from '#components/shell-commands'
import { useCommandActions } from '#components/use-command-actions'
import { useCommandRun } from '#components/use-command-run'
import { useCopyToClipboard } from '#components/use-copy-to-clipboard'

// The same as those of a reference card.
const OPEN_DELAY_MS = 200
const CLOSE_DELAY_MS = 300

type CommandContext = NonNullable<
  MarkdownComponentContextValue['commandContext']
>

type InlineCommandProps = {
  code: string
  context: CommandContext
  // The code as it is shown when it cannot be run.
  children: ReactNode
}

/** Inline code of a message, pressable when it is a command. */
export function InlineCommand({ code, context, children }: InlineCommandProps) {
  // Without a space there is neither a marker nor an argument.
  const shellCommands = useShellCommands(/\s/.test(code.trim()))
  const command = inlineCommand(code, shellCommands)
  return command === null ? (
    children
  ) : (
    <RunnableCommand code={code} command={command} context={context} />
  )
}

type RunnableCommandProps = {
  code: string
  command: string
  context: CommandContext
}

function RunnableCommand({ code, command, context }: RunnableCommandProps) {
  const { isMobile = false } = useMarkdownSessionLinks()
  const { preview } = useCommandActions()
  const { status: copyStatus, copy } = useCopyToClipboard(command)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const frameRef = useRef<HTMLDivElement | null>(null)
  const [open, setOpen] = useState(false)
  // The frame of a command in a modal dialog goes into the dialog, which covers
  // the rest of the page.
  const [dialog, setDialog] = useState<HTMLDialogElement>()
  const [cwd, setCwd] = useState<string | null>(null)
  const [hovered, setHovered] = useState(false)
  const [focused, setFocused] = useState(false)
  const openTimer = useRef<number | undefined>(undefined)
  const focusFrame = useRef(false)
  const returningFocus = useRef(false)

  const close = () => {
    window.clearTimeout(openTimer.current)
    focusFrame.current = false
    setOpen(false)
    setHovered(false)
    setFocused(false)
  }

  const { state, start, cancel, stop, runButtonRef, cancelButtonRef } =
    useCommandRun({
      commands: [command],
      context,
      onCountEnd: (cancelHadFocus) => {
        if (!cancelHadFocus) return
        // The sheet of a phone keeps the focus inside, on whatever takes the
        // place of Cancel.
        if (isMobile) focusFrame.current = true
        else triggerRef.current?.focus()
      },
      onShowOutput: close,
    })

  const show = () => {
    window.clearTimeout(openTimer.current)
    if (open) return
    setDialog(triggerRef.current?.closest('dialog') ?? undefined)
    setOpen(true)
  }

  useEffect(() => {
    if (!open) return
    let current = true
    // The directory is left empty until the server answers, or if it cannot.
    preview(
      {
        sessionId: context.sessionId,
        sessionTitle: context.sessionTitle,
        messageText: context.messageText,
        commands: [command],
      },
      (answer) => {
        if (current) setCwd(answer)
      },
      () => undefined,
    )
    return () => {
      current = false
      setCwd(null)
    }
  }, [open])

  const held = hovered || focused || state.status === 'counting'
  useEffect(() => {
    if (!open || isMobile || held) return
    const timer = window.setTimeout(() => {
      setOpen(false)
    }, CLOSE_DELAY_MS)
    return () => {
      window.clearTimeout(timer)
    }
  }, [open, isMobile, held])

  useEffect(
    () => () => {
      window.clearTimeout(openTimer.current)
    },
    [],
  )

  // A new function on every render, so that React calls it after each one.
  const setFrame = (frame: HTMLDivElement | null) => {
    frameRef.current = frame
    if (frame === null || !focusFrame.current) return
    focusFrame.current = false
    // The popup may not be positioned yet, so focusing must not scroll the page.
    // On a phone this is the end of the count, after which a late key must not
    // reach the Cancel of the running command.
    frame
      .querySelector<HTMLElement>(
        isMobile ? 'button:not(.command-frame-stop)' : 'button',
      )
      ?.focus({ preventScroll: true })
  }

  const closeOnEscape = (event: KeyboardEvent) => {
    if (!open || event.key !== 'Escape' || event.nativeEvent.isComposing) return
    event.preventDefault()
    event.stopPropagation()
    close()
    returningFocus.current = true
    triggerRef.current?.focus()
    returningFocus.current = false
  }

  const frame = (
    <CommandFrame
      ref={setFrame}
      cwd={cwd ?? (state.status === 'counting' ? state.cwd : null)}
      run={{
        state,
        onRun: start,
        onCancel: cancel,
        onStop: stop,
        runButtonRef,
        cancelButtonRef,
      }}
      copyStatus={copyStatus}
      onCopy={copy}
    />
  )

  return (
    <>
      <CommandCode
        ref={triggerRef}
        code={code}
        state={state}
        aria-expanded={open}
        onKeyDown={closeOnEscape}
        onClick={(event) => {
          event.stopPropagation()
          show()
          if (isMobile) return
          const first = frameRef.current?.querySelector('button')
          if (first === null || first === undefined) focusFrame.current = true
          else first.focus()
        }}
        onFocus={() => {
          setFocused(true)
          if (!isMobile && !returningFocus.current) show()
        }}
        onBlur={() => {
          setFocused(false)
        }}
        onPointerEnter={() => {
          if (isMobile) return
          setHovered(true)
          window.clearTimeout(openTimer.current)
          openTimer.current = window.setTimeout(show, OPEN_DELAY_MS)
        }}
        onPointerLeave={() => {
          setHovered(false)
          window.clearTimeout(openTimer.current)
        }}
      />
      {!open ? null : isMobile ? (
        <MobileSheet
          label="Command"
          onClose={() => {
            cancel()
            close()
          }}
          portal={dialog ?? true}
          stopPropagation
        >
          {frame}
        </MobileSheet>
      ) : (
        <Tooltip.Root
          open
          // Only the handlers here close it. Without this, Escape would be taken
          // from the rest of the page while the frame is just hovered open.
          onOpenChange={(_, details) => {
            details.cancel()
            details.allowPropagation()
          }}
        >
          <Tooltip.Portal container={dialog}>
            <Tooltip.Positioner
              className="command-popover"
              anchor={triggerRef}
              side="bottom"
              align="start"
            >
              <Tooltip.Popup
                // What holds the command must not take these as its own.
                onClick={(event) => {
                  event.stopPropagation()
                }}
                onPointerDown={(event) => {
                  event.stopPropagation()
                }}
                onPointerEnter={() => {
                  setHovered(true)
                }}
                onPointerLeave={() => {
                  setHovered(false)
                }}
                onFocus={() => {
                  setFocused(true)
                }}
                onBlur={() => {
                  setFocused(false)
                }}
                onKeyDown={closeOnEscape}
              >
                {frame}
              </Tooltip.Popup>
            </Tooltip.Positioner>
          </Tooltip.Portal>
        </Tooltip.Root>
      )}
    </>
  )
}
