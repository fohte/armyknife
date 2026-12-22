import '#components/markdown-editor.css'

import { defaultKeymap, history, historyKeymap } from '@codemirror/commands'
import { markdown } from '@codemirror/lang-markdown'
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { languages } from '@codemirror/language-data'
import { Compartment, EditorState } from '@codemirror/state'
import { EditorView, keymap } from '@codemirror/view'
import { tags } from '@lezer/highlight'
import { useEffect, useRef } from 'react'

const githubDarkHighlightStyle = HighlightStyle.define([
  {
    tag: [
      tags.heading,
      tags.heading1,
      tags.heading2,
      tags.heading3,
      tags.heading4,
      tags.heading5,
      tags.heading6,
    ],
    color: '#79b8ff',
    fontWeight: 'bold',
  },
  { tag: tags.emphasis, color: '#e1e4e8', fontStyle: 'italic' },
  { tag: tags.strong, color: '#e1e4e8', fontWeight: 'bold' },
  {
    tag: tags.link,
    color: '#dbedff',
    textDecoration: 'underline',
  },
  { tag: tags.url, color: '#79b8ff' },
  {
    tag: tags.monospace,
    color: '#79b8ff',
    backgroundColor: '#2f363d',
  },
  { tag: tags.comment, color: '#6a737d' },
  { tag: tags.keyword, color: '#f97583' },
  { tag: tags.string, color: '#9ecbff' },
  { tag: tags.escape, color: '#85e89d' },
  { tag: tags.regexp, color: '#dbedff' },
  {
    tag: [tags.number, tags.bool, tags.null, tags.constant(tags.variableName)],
    color: '#79b8ff',
  },
  { tag: tags.function(tags.variableName), color: '#b392f0' },
  { tag: [tags.className, tags.typeName, tags.namespace], color: '#b392f0' },
  { tag: tags.tagName, color: '#85e89d' },
  { tag: [tags.propertyName, tags.attributeName], color: '#79b8ff' },
  { tag: tags.variableName, color: '#ffab70' },
  { tag: tags.processingInstruction, color: '#ffab70' },
])

type MarkdownEditorProps = {
  value: string
  disabled: boolean
  onChange: (value: string) => void
}

export function MarkdownEditor({
  value,
  disabled,
  onChange,
}: MarkdownEditorProps) {
  const containerRef = useRef<HTMLDivElement>(null)
  const editorRef = useRef<EditorView | null>(null)
  const editableCompartment = useRef(new Compartment())
  const disabledRef = useRef(disabled)
  const onChangeRef = useRef(onChange)

  disabledRef.current = disabled

  useEffect(() => {
    onChangeRef.current = onChange
  }, [onChange])

  useEffect(() => {
    const container = containerRef.current
    if (container === null) return
    const editor = new EditorView({
      state: EditorState.create({
        doc: value,
        extensions: [
          markdown({ codeLanguages: languages }),
          editableCompartment.current.of(
            EditorView.editable.of(!disabledRef.current),
          ),
          history(),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          syntaxHighlighting(githubDarkHighlightStyle),
          EditorView.lineWrapping,
          EditorView.contentAttributes.of({
            'aria-label': 'Markdown body',
            autocapitalize: 'sentences',
            spellcheck: 'true',
          }),
          EditorView.updateListener.of((update) => {
            if (update.docChanged)
              onChangeRef.current(update.state.doc.toString())
          }),
        ],
      }),
      parent: container,
    })
    editorRef.current = editor
    return () => {
      editor.destroy()
      editorRef.current = null
    }
  }, [])

  useEffect(() => {
    editorRef.current?.dispatch({
      effects: editableCompartment.current.reconfigure(
        EditorView.editable.of(!disabled),
      ),
    })
  }, [disabled])

  useEffect(() => {
    const editor = editorRef.current
    if (editor === null || editor.state.doc.toString() === value) return
    editor.dispatch({
      changes: { from: 0, to: editor.state.doc.length, insert: value },
    })
  }, [value])

  return <div className="review-document-editor" ref={containerRef} />
}
