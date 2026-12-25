import { type MouseEvent, type ReactNode, useContext } from 'react'
import type { Components } from 'react-markdown'

import { FileAnchor } from '#components/file-anchor'
import { isModifiedClick } from '#components/is-modified-click'
import {
  InLinkContext,
  MarkdownComponentContext,
} from '#components/markdown-component-context'
import { useReferenceLinks } from '#components/markdown-reference-links'
import { findWebUiLink } from '#components/web-ui-link-target'
import { FileScopeContext } from '#referenced-files'

// A link inside a link is not valid, so a file path or a command in one stays
// as code.
function withoutControls(children: ReactNode) {
  return (
    <FileScopeContext.Provider value={null}>
      <InLinkContext.Provider value>{children}</InLinkContext.Provider>
    </FileScopeContext.Provider>
  )
}

type MarkdownImageNode = {
  children?: MarkdownImageNode[]
  tagName?: string
  type: string
}

function messageLinkTarget(href: string) {
  const currentUrl = new URL(window.location.href)
  if (!URL.canParse(href, currentUrl)) return null
  const targetUrl = new URL(href, currentUrl)
  if (targetUrl.origin !== currentUrl.origin) return null
  const sessionId = targetUrl.searchParams.get('session')
  const messageId = targetUrl.searchParams.get('message')
  return sessionId === null ||
    sessionId === '' ||
    messageId === null ||
    messageId === ''
    ? null
    : { sessionId, messageId }
}

function selectMessageLink(
  event: MouseEvent<HTMLAnchorElement>,
  href: string | undefined,
  onSelectMessage?: (sessionId: string, messageId: string) => void,
) {
  if (href === undefined || onSelectMessage === undefined) return false
  if (isModifiedClick(event)) return false
  const target = messageLinkTarget(href)
  if (target === null) return false
  event.preventDefault()
  onSelectMessage(target.sessionId, target.messageId)
  return true
}

function containsMarkdownImage(node: MarkdownImageNode): boolean {
  return (
    node.tagName === 'img' ||
    (node.children?.some(containsMarkdownImage) ?? false)
  )
}

export const MarkdownAnchor: NonNullable<Components['a']> = ({
  node,
  href,
  children: written,
  ...props
}) => {
  const { onSelectMessage, webUis, onOpenWebUi } = useContext(
    MarkdownComponentContext,
  )
  const { renderAnchor } = useReferenceLinks()
  if (node?.tagName !== 'a') return null
  const children = withoutControls(written)
  const referenceLink = renderAnchor(href, children)
  const webUiLink = findWebUiLink(href, webUis)
  const linkedMarkdownImage =
    referenceLink === null &&
    href !== undefined &&
    href !== '' &&
    node.children.some(containsMarkdownImage)
  const handleMessageClick = (event: MouseEvent<HTMLAnchorElement>) => {
    selectMessageLink(event, href, onSelectMessage)
  }
  if (referenceLink === null && webUiLink !== null) {
    const handleClick = (event: MouseEvent<HTMLAnchorElement>) => {
      if (selectMessageLink(event, href, onSelectMessage)) return
      if (href === undefined || isModifiedClick(event)) return
      if (onOpenWebUi === undefined) return
      event.preventDefault()
      onOpenWebUi(webUiLink.webUi, href)
    }
    const link = linkedMarkdownImage ? (
      <span className="markdown-linked-image">
        {children}
        <a
          className="markdown-image-link"
          href={href}
          target="_blank"
          rel="noopener noreferrer"
          {...(onOpenWebUi === undefined && onSelectMessage === undefined
            ? {}
            : { onClick: handleClick })}
        >
          Open link
        </a>
      </span>
    ) : (
      <a
        {...props}
        href={href}
        target="_blank"
        rel="noopener noreferrer"
        {...(onOpenWebUi === undefined && onSelectMessage === undefined
          ? {}
          : { onClick: handleClick })}
      >
        {children}
      </a>
    )
    return (
      <span className="markdown-web-ui-link">
        {link}
        <span className="markdown-web-ui-link-name">
          {webUiLink.webUi.name}
        </span>
      </span>
    )
  }
  if (linkedMarkdownImage) {
    return (
      <span className="markdown-linked-image">
        {children}
        <a
          className="markdown-image-link"
          href={href}
          target="_blank"
          rel="noopener noreferrer"
          {...(onSelectMessage === undefined
            ? {}
            : { onClick: handleMessageClick })}
        >
          Open link
        </a>
      </span>
    )
  }
  return (
    referenceLink ?? (
      <FileAnchor node={node} label={children}>
        <a
          {...props}
          href={href}
          target="_blank"
          rel="noopener noreferrer"
          {...(onSelectMessage === undefined
            ? {}
            : { onClick: handleMessageClick })}
        >
          {children}
        </a>
      </FileAnchor>
    )
  )
}

// An ordinary link that cannot be pressed is only its label.
export const StillMarkdownAnchor: NonNullable<Components['a']> = ({
  node,
  href,
  children: written,
}) => {
  const { renderAnchor } = useReferenceLinks()
  if (node?.tagName !== 'a') return null
  const children = withoutControls(written)
  return (
    renderAnchor(href, children) ?? (
      <FileAnchor node={node} label={children}>
        {children}
      </FileAnchor>
    )
  )
}

export const InlineMarkdownAnchor: NonNullable<Components['a']> = ({
  node,
  href,
  children: written,
}) => {
  const { renderAnchor } = useReferenceLinks()
  if (node?.tagName !== 'a') return null
  const children = withoutControls(written)
  return (
    renderAnchor(href, children) ?? (
      <FileAnchor node={node} label={children}>
        <span className="markdown-link-text">{href ?? children}</span>
      </FileAnchor>
    )
  )
}
