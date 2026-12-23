import type {
  MarkdownFile,
  MarkdownNode,
  MarkdownRoot,
} from '#components/markdown-message-types'

export function remarkHtmlBreaks() {
  return (tree: MarkdownRoot) => {
    function visit(node: MarkdownNode) {
      if (
        node.type === 'html' &&
        /^<br\s*\/?>$/i.test(node.value?.trim() ?? '')
      ) {
        node.type = 'break'
        delete node.value
        return
      }

      node.children?.forEach(visit)
    }

    visit(tree)
  }
}

export function remarkTrimNonAsciiAutolinks() {
  return (tree: MarkdownRoot, file: MarkdownFile) => {
    const source =
      typeof file.value === 'string'
        ? file.value
        : new TextDecoder().decode(file.value)

    function visit(node: MarkdownNode) {
      const children = node.children
      if (children === undefined) return

      for (let index = 0; index < children.length; index += 1) {
        const child = children[index]
        if (child === undefined) continue

        const text = child.children?.[0]
        const start = child.position?.start.offset
        const end = child.position?.end.offset
        const raw =
          start === undefined || end === undefined
            ? undefined
            : source.slice(start, end)

        if (
          child.type === 'link' &&
          child.url !== undefined &&
          child.children?.length === 1 &&
          text?.type === 'text' &&
          text.value === child.url &&
          raw === child.url
        ) {
          // Source equality excludes explicit Markdown links, whose source includes link syntax.
          const splitAt = child.url.search(/[^\x00-\x7F]/)
          if (splitAt !== -1) {
            const suffix = child.url.slice(splitAt)
            child.url = child.url.slice(0, splitAt)
            text.value = child.url
            children.splice(index + 1, 0, { type: 'text', value: suffix })
            index += 1
          }
        }

        visit(child)
      }
    }

    visit(tree)
  }
}

// Leaves only inline syntax, so that a title such as `1. foo` or `# foo` stays
// one line of text.
export function remarkInlineOnly(this: { data: () => object }) {
  const data: { micromarkExtensions?: object[] } = this.data()
  data.micromarkExtensions = [
    ...(data.micromarkExtensions ?? []),
    {
      disable: {
        null: [
          'blockQuote',
          'codeFenced',
          'codeIndented',
          'definition',
          'gfmFootnoteDefinition',
          'headingAtx',
          'htmlFlow',
          'labelStartImage',
          'list',
          'setextUnderline',
          'table',
          'thematicBreak',
        ],
      },
    },
  ]
}
