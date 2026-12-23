import '#components/markdown-message.css'

import {
  Children,
  createContext,
  isValidElement,
  memo,
  type ReactNode,
  useContext,
  useEffect,
} from 'react'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'

import { BangCommandActions } from '#components/bang-command'
import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { FileLink } from '#components/file-link'
import { ImageLightbox } from '#components/image-lightbox'
import {
  InlineMarkdownAnchor,
  MarkdownAnchor,
  StillMarkdownAnchor,
} from '#components/markdown-anchor'
import { useMarkdownCommandContext } from '#components/markdown-command-context'
import {
  MarkdownComponentContext,
  type MarkdownComponentContextValue,
} from '#components/markdown-component-context'
import { MarkdownDetails } from '#components/markdown-details'
import {
  displayMarkdownImagePath,
  getMappedImageSource,
  isUnmappedLocalImagePath,
} from '#components/markdown-image-source'
import type {
  MarkdownFile,
  MarkdownNode,
  MarkdownRoot,
} from '#components/markdown-message-types'
import {
  ReferencesAsWritten,
  useReferenceLinks,
  useReferenceWriter,
  useWithoutLinkedTitle,
} from '#components/markdown-reference-links'
import { findSessionIds } from '#components/markdown-references'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { StillReferences } from '#components/reference-link'
import { rehypeHighlightLines } from '#components/rehype-highlight-lines'
import { remarkMarkdownDetails } from '#components/remark-markdown-details'
import { SyntaxCodeBlock } from '#components/syntax-code-block'
import { unwrapTaggedMessage } from '#components/unwrap-tagged-message'
import { type LineRange, parseFileReference } from '#file-reference'

export { MarkdownSessionLinksProvider } from '#components/markdown-session-links'

const CodeBlockContext = createContext(false)

function remarkHtmlBreaks() {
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

function remarkTrimNonAsciiAutolinks() {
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
function remarkInlineOnly(this: { data: () => object }) {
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

type MarkdownMessageProps = {
  children: string
  className?: string
  imageSources?: Readonly<Record<string, string | null>>
  unmappedImagePathsAreLocal?: boolean
  inline?: boolean
  // Shows the text as the title of a card, with inline syntax only. The links
  // of a `still` title cannot be pressed, so that it can go inside a button.
  asTitle?: 'link' | 'still'
  mobile?: boolean
  sessionId?: string
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
  // Given for the content of a file, which is shown as it is, with the blocks
  // of these lines of it marked.
  highlightedLines?: LineRange | null
}

function textContent(value: ReactNode): string | undefined {
  if (typeof value === 'string') return value
  const parts = Children.toArray(value).map((child) => {
    if (typeof child === 'string' || typeof child === 'number')
      return String(child)
    if (isValidElement<{ children?: ReactNode }>(child)) {
      return textContent(child.props.children) ?? ''
    }
    return ''
  })
  return parts.length === 0 ? undefined : parts.join('')
}

function inlineBangCommand(code: string): string | null {
  const command = code.startsWith('! ') ? code.slice(2).trim() : ''
  return command.length === 0 ? null : command
}

function blockBangCommands(code: string): string[] {
  return code.split(/\r?\n/).flatMap((line) => {
    const command = line.startsWith('! ') ? line.slice(2).trim() : ''
    return command.length === 0 ? [] : [command]
  })
}

const MarkdownCode: NonNullable<Components['code']> = ({ node, ...props }) => {
  const isCodeBlock = useContext(CodeBlockContext)
  const { commandContext, mobile } = useContext(MarkdownComponentContext)
  const { linkInlineCode, linkCodeBlock } = useReferenceLinks()
  const asWritten = useContext(ReferencesAsWritten)
  if (node?.tagName !== 'code') return props.children
  const { className, children, ...codeProps } = props
  // Code in the label of a GitHub link gets no links of its own.
  if (node.properties['data-plain'] !== undefined) {
    return <code className={className}>{children}</code>
  }
  const text = typeof children === 'string' ? children : null
  const language = className?.match(/(?:^|\s)language-([\w-]+)/)?.[1]
  const fileReference =
    isCodeBlock || asWritten || text === null ? null : parseFileReference(text)
  const inlineCode = (
    <code className={className} {...codeProps}>
      {text === null ? children : linkInlineCode(text)}
    </code>
  )
  const code =
    isCodeBlock && text !== null ? (
      <SyntaxCodeBlock
        code={text}
        language={language ?? 'text'}
        {...linkCodeBlock(text)}
        copyable
      />
    ) : fileReference === null ? (
      inlineCode
    ) : (
      <FileLink reference={fileReference}>{inlineCode}</FileLink>
    )
  if (commandContext === undefined || text === null || isCodeBlock) return code
  const command = inlineBangCommand(text)
  if (command === null) return code
  return (
    <span className="bang-command-inline">
      {code}
      <BangCommandActions
        commands={[command]}
        messageText={commandContext.messageText}
        sessionTitle={commandContext.sessionTitle}
        {...(mobile === undefined ? {} : { mobile })}
        {...(commandContext.onCommandExecuted === undefined
          ? {}
          : { onCommandExecuted: commandContext.onCommandExecuted })}
        {...(commandContext.onCommandStarted === undefined
          ? {}
          : { onCommandStarted: commandContext.onCommandStarted })}
        sessionId={commandContext.sessionId}
      />
    </span>
  )
}

const MarkdownPre: NonNullable<Components['pre']> = ({ children }) => {
  const { commandContext, mobile } = useContext(MarkdownComponentContext)
  const codeText = Children.toArray(children).flatMap((child) => {
    if (!isValidElement<{ children?: ReactNode }>(child)) return []
    return [textContent(child.props.children)]
  })[0]
  const commands = codeText === undefined ? [] : blockBangCommands(codeText)
  const codeBlock = (
    <CodeBlockContext.Provider value>{children}</CodeBlockContext.Provider>
  )
  if (commandContext === undefined || commands.length === 0) return codeBlock
  return (
    <div className="markdown-code-block">
      {codeBlock}
      <BangCommandActions
        commands={commands}
        messageText={commandContext.messageText}
        sessionTitle={commandContext.sessionTitle}
        {...(mobile === undefined ? {} : { mobile })}
        {...(commandContext.onCommandExecuted === undefined
          ? {}
          : { onCommandExecuted: commandContext.onCommandExecuted })}
        {...(commandContext.onCommandStarted === undefined
          ? {}
          : { onCommandStarted: commandContext.onCommandStarted })}
        sessionId={commandContext.sessionId}
      />
    </div>
  )
}

const MarkdownParagraph: NonNullable<Components['p']> = ({ children }) => (
  <span>{children}</span>
)

const MarkdownImage: NonNullable<Components['img']> = ({ src, alt, title }) => {
  const { imageSources, unmappedImagePathsAreLocal } = useContext(
    MarkdownComponentContext,
  )
  if (src === undefined || src === '') return null
  const mappedImage = getMappedImageSource(src, imageSources)
  if (
    mappedImage?.source === null ||
    (unmappedImagePathsAreLocal === true &&
      mappedImage === undefined &&
      isUnmappedLocalImagePath(src))
  ) {
    return (
      <span className="markdown-image-unavailable">
        表示できません: {mappedImage?.path ?? displayMarkdownImagePath(src)}
      </span>
    )
  }

  return (
    <ImageLightbox
      src={mappedImage?.source ?? src}
      alt={alt ?? ''}
      {...(title === undefined ? {} : { title })}
      loading="lazy"
      decoding="async"
      imageClassName="chat-user-image"
    />
  )
}

const markdownComponents: Components = {
  a: MarkdownAnchor,
  code: MarkdownCode,
  details: MarkdownDetails,
  img: MarkdownImage,
  pre: MarkdownPre,
}

const inlineMarkdownComponents: Components = {
  ...markdownComponents,
  p: MarkdownParagraph,
  a: InlineMarkdownAnchor,
}

const titleMarkdownComponents: Components = {
  ...markdownComponents,
  p: MarkdownParagraph,
}

const stillTitleMarkdownComponents: Components = {
  ...titleMarkdownComponents,
  a: StillMarkdownAnchor,
}

export const MarkdownMessage = memo(function MarkdownMessage({
  children,
  className,
  imageSources,
  unmappedImagePathsAreLocal,
  inline = false,
  asTitle,
  mobile = false,
  sessionId,
  onCommandExecuted,
  onCommandStarted,
  highlightedLines,
}: MarkdownMessageProps) {
  const sessionLinks = useMarkdownSessionLinks()
  const { remarkReferenceLinks } = useReferenceLinks()
  const inheritedMarkdownContext = useContext(MarkdownComponentContext)
  const inheritedCommandContext = useMarkdownCommandContext()
  // A title offers no `! command` to run.
  const commandSessionId =
    asTitle === undefined
      ? (sessionId ?? inheritedCommandContext?.sessionId)
      : undefined
  const isInline = inline || asTitle !== undefined
  const commandSessionTitle = inheritedCommandContext?.sessionTitle ?? 'Session'
  const commandExecutedCallback =
    onCommandExecuted ?? inheritedCommandContext?.onCommandExecuted
  const commandStartedCallback =
    onCommandStarted ?? inheritedCommandContext?.onCommandStarted
  const rootClassName = [
    'markdown-message',
    ...(asTitle === undefined ? [] : ['markdown-title']),
    ...(className === undefined ? [] : [className]),
  ].join(' ')

  const markdownSource =
    isInline || highlightedLines !== undefined
      ? children
      : unwrapTaggedMessage(children)
  const shownSource = useWithoutLinkedTitle(markdownSource)
  const writerId = useReferenceWriter()
  const { requestReferences, requestItems } = sessionLinks
  useEffect(() => {
    requestReferences?.(findSessionIds(markdownSource))
  }, [markdownSource, requestReferences])
  useEffect(() => {
    requestItems?.(markdownSource, writerId)
  }, [markdownSource, writerId, requestItems])
  const componentContext: MarkdownComponentContextValue = {
    webUis: sessionLinks.webUis ?? [],
    ...(imageSources === undefined ? {} : { imageSources }),
    unmappedImagePathsAreLocal:
      unmappedImagePathsAreLocal ??
      inheritedMarkdownContext.unmappedImagePathsAreLocal ??
      true,
    mobile,
    ...(sessionLinks.onSelectMessage === undefined
      ? {}
      : { onSelectMessage: sessionLinks.onSelectMessage }),
    ...(sessionLinks.onOpenWebUi === undefined
      ? {}
      : { onOpenWebUi: sessionLinks.onOpenWebUi }),
    ...(commandSessionId === undefined
      ? {}
      : {
          commandContext: {
            messageText: children,
            sessionId: commandSessionId,
            sessionTitle: commandSessionTitle,
            ...(commandExecutedCallback === undefined
              ? {}
              : { onCommandExecuted: commandExecutedCallback }),
            ...(commandStartedCallback === undefined
              ? {}
              : { onCommandStarted: commandStartedCallback }),
          },
        }),
  }
  const components =
    asTitle === 'still'
      ? stillTitleMarkdownComponents
      : asTitle === 'link'
        ? titleMarkdownComponents
        : inline
          ? inlineMarkdownComponents
          : markdownComponents
  const message = (
    <MarkdownComponentContext.Provider value={componentContext}>
      <ReactMarkdown
        components={components}
        remarkPlugins={[
          remarkGfm,
          // A title has no blocks, so it has no `<details>` either.
          asTitle === undefined ? remarkMarkdownDetails : remarkInlineOnly,
          remarkHtmlBreaks,
          // Before the references, which read the URL of a link.
          remarkTrimNonAsciiAutolinks,
          remarkReferenceLinks,
        ]}
        rehypePlugins={
          highlightedLines === undefined || highlightedLines === null
            ? []
            : [[rehypeHighlightLines, highlightedLines]]
        }
      >
        {shownSource}
      </ReactMarkdown>
    </MarkdownComponentContext.Provider>
  )

  return isInline ? (
    <StillReferences.Provider value={asTitle === 'still'}>
      <span className={rootClassName}>{message}</span>
    </StillReferences.Provider>
  ) : (
    <div className={rootClassName}>{message}</div>
  )
})
