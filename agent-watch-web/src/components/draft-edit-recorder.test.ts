import { Compartment, type EditorState, StateEffect } from '@codemirror/state'
import { EditorView } from '@codemirror/view'
import { onTestFinished } from 'vitest'

function describeNode(node: EventTarget | null): string {
  if (node instanceof Text) {
    return `#text ${JSON.stringify(node.data)} in ${describeNode(node.parentNode)}`
  }
  if (!(node instanceof Element)) {
    return node instanceof Node ? node.nodeName : 'none'
  }
  const classes = Array.from(node.classList, (name) => `.${name}`).join('')
  const label = node.getAttribute('aria-label')
  return `${node.localName}${classes}${label === null ? '' : `[aria-label=${JSON.stringify(label)}]`}`
}

function describeDomSelection(): string {
  const selection = document.getSelection()
  if (selection === null) return 'none'
  return `anchor ${describeNode(selection.anchorNode)} @${String(selection.anchorOffset)}, focus ${describeNode(selection.focusNode)} @${String(selection.focusOffset)}`
}

function readState(state: EditorState) {
  return {
    doc: state.doc.toString(),
    selection: state.selection.ranges.map(
      ({ anchor, head }) => `${String(anchor)}-${String(head)}`,
    ),
  }
}

// Records what happens while a test edits a draft, so that a wait that times
// out reports the editor and screen state and how they got there.
export function recordDraftEditing(container: HTMLElement) {
  const findEditor = () => {
    const dom = container.querySelector<HTMLElement>(
      '.review-document-editor .cm-editor',
    )
    return dom === null ? null : EditorView.findFromDOM(dom)
  }
  const editorLines = () =>
    Array.from(
      container.querySelectorAll('.review-document-editor .cm-line'),
      (line) => line.textContent,
    )
  const previewText = () =>
    container.querySelector('.review-document-body')?.textContent ?? null

  const editor = findEditor()
  if (editor === null) throw new Error('There is no draft editor to record')

  const start = performance.now()
  const elapsed = () => `+${(performance.now() - start).toFixed(1)}ms`
  const history: string[] = []
  const log = (event: string, state = editor.state) => {
    history.push(
      `${elapsed()} ${event} | cm ${JSON.stringify(readState(state))} | dom ${describeDomSelection()}`,
    )
  }

  const abort = new AbortController()
  const { signal } = abort
  for (const type of ['focus', 'blur'] as const) {
    window.addEventListener(
      type,
      () => {
        log(`window ${type}`)
      },
      { signal },
    )
  }
  for (const type of [
    'focusin',
    'focusout',
    'selectionchange',
    'beforeinput',
    'input',
  ] as const) {
    document.addEventListener(
      type,
      (event) => {
        const input =
          event instanceof InputEvent
            ? ` ${event.inputType} data=${JSON.stringify(event.data)}`
            : ''
        log(`${type}${input} on ${describeNode(event.target)}`)
      },
      { capture: true, signal },
    )
  }

  const listener = new Compartment()
  editor.dispatch({
    effects: StateEffect.appendConfig.of(
      listener.of(
        EditorView.updateListener.of((update) => {
          const selectionChanged = !update.startState.selection.eq(
            update.state.selection,
          )
          log(
            `codemirror update docChanged=${String(update.docChanged)} selectionChanged=${String(selectionChanged)} focusChanged=${String(update.focusChanged)}`,
            update.state,
          )
        }),
      ),
    ),
  })

  let preview = previewText()
  const observer = new MutationObserver((records) => {
    const editorChanged = records.some(({ target }) => {
      const element = target instanceof Element ? target : target.parentElement
      return element !== null && element.closest('.cm-content') !== null
    })
    if (editorChanged)
      log(`cm-content DOM lines ${JSON.stringify(editorLines())}`)
    const next = previewText()
    if (next === preview) return
    preview = next
    log(`preview text ${JSON.stringify(next)}`)
  })
  observer.observe(container, {
    childList: true,
    characterData: true,
    subtree: true,
  })

  onTestFinished(() => {
    abort.abort()
    observer.disconnect()
    editor.dispatch({ effects: listener.reconfigure([]) })
  })

  return {
    describeTimeout: (waitingFor: string, expected: string) => () => {
      const current = findEditor()
      const state = {
        editor:
          current === null
            ? null
            : {
                replacedSinceRecordingStarted: current !== editor,
                ...readState(current.state),
                hasFocus: current.hasFocus,
              },
        editorLines: editorLines(),
        previewText: previewText(),
        title:
          container.querySelector<HTMLInputElement | HTMLTextAreaElement>(
            'textarea[aria-label="Draft title"], .review-document-frontmatter input[type="text"]',
          )?.value ?? null,
        pressedView:
          container.querySelector(
            '.review-document-view-toggle button[aria-pressed="true"]',
          )?.textContent ?? null,
        domSelection: describeDomSelection(),
        activeElement: describeNode(document.activeElement),
        documentHasFocus: document.hasFocus(),
      }
      return [
        `Timed out at ${elapsed()} waiting for ${waitingFor} to be ${JSON.stringify(expected)}`,
        `State: ${JSON.stringify(state, null, 2)}`,
        'History:',
        ...history,
      ].join('\n')
    },
  }
}
