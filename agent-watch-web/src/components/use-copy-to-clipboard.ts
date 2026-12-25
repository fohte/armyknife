import { Result } from 'neverthrow'
import { useEffect, useRef, useState } from 'react'

export type CopyStatus = 'idle' | 'copied' | 'failed'

function copyWithExecCommand(text: string): boolean {
  const previouslyFocused = document.activeElement
  const textarea = document.createElement('textarea')
  textarea.value = text
  textarea.setAttribute('readonly', '')
  textarea.style.position = 'fixed'
  textarea.style.opacity = '0'
  textarea.style.left = '0'
  textarea.style.top = '0'
  // A modal's focus trap takes the focus back from a textarea outside it.
  const host =
    previouslyFocused?.closest('[aria-modal="true"]') ?? document.body
  host.append(textarea)
  textarea.select()
  textarea.setSelectionRange(0, text.length)

  const copied = Result.fromThrowable(
    () => {
      const execCommand: unknown = Reflect.get(document, 'execCommand')
      if (typeof execCommand !== 'function') return false
      const result: unknown = Reflect.apply(execCommand, document, ['copy'])
      return result === true
    },
    (error: unknown) => error,
  )().match(
    (didCopy) => didCopy,
    () => false,
  )
  textarea.remove()
  if (
    previouslyFocused instanceof HTMLElement &&
    previouslyFocused.isConnected
  ) {
    previouslyFocused.focus({ preventScroll: true })
  }
  return copied
}

function copyTextToClipboard(text: string): Promise<boolean> {
  const clipboard: unknown = Reflect.get(navigator, 'clipboard')
  const writeText: unknown =
    typeof clipboard === 'object' && clipboard !== null
      ? Reflect.get(clipboard, 'writeText')
      : undefined

  if (typeof writeText !== 'function') {
    return Promise.resolve(copyWithExecCommand(text))
  }

  return Promise.resolve()
    .then(() => {
      const result: unknown = Reflect.apply(writeText, clipboard, [text])
      return Promise.resolve(result)
    })
    .then(
      () => true,
      () => Promise.resolve(copyWithExecCommand(text)),
    )
}

export function useCopyToClipboard(defaultText = '') {
  const [status, setStatus] = useState<CopyStatus>('idle')
  const resetTimeoutRef = useRef<number | null>(null)
  const requestIdRef = useRef(0)

  useEffect(
    () => () => {
      requestIdRef.current += 1
      if (resetTimeoutRef.current !== null) {
        window.clearTimeout(resetTimeoutRef.current)
      }
    },
    [],
  )

  const copyText = (text: string) => {
    requestIdRef.current += 1
    const requestId = requestIdRef.current
    if (resetTimeoutRef.current !== null) {
      window.clearTimeout(resetTimeoutRef.current)
      resetTimeoutRef.current = null
    }
    setStatus('idle')
    void copyTextToClipboard(text).then((copied) => {
      if (requestIdRef.current !== requestId) return
      setStatus(copied ? 'copied' : 'failed')
      resetTimeoutRef.current = window.setTimeout(() => {
        setStatus('idle')
        resetTimeoutRef.current = null
      }, 1500)
    })
  }

  const copy = () => {
    copyText(defaultText)
  }

  return { status, copy, copyText }
}
