import { EditorView } from '@codemirror/view'

// Playwright's `fill` focuses, selects all and inserts within a few ms, so
// CodeMirror takes the caret for one the browser reset on focus, and drops the
// inserted text before reading it.
export function replaceDraftBody(container: HTMLElement, body: string) {
  const content = container.querySelector<HTMLElement>(
    '[aria-label="Markdown body"]',
  )
  const view = content === null ? null : EditorView.findFromDOM(content)
  if (view === null) throw new Error('There is no draft body editor')
  if (!view.state.facet(EditorView.editable)) {
    throw new Error('The draft body editor is not editable')
  }
  view.dispatch({
    changes: { from: 0, to: view.state.doc.length, insert: body },
  })
}
