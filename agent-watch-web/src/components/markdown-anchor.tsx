import { type MouseEvent, type ReactNode, useContext } from 'react'
import type { Components } from 'react-markdown'

import { MarkdownComponentContext } from '#components/markdown-component-context'
import { SessionLink } from '#components/session-link'
import { findWebUiLink } from '#components/web-ui-link-target'
import type { SessionLinkTarget } from '#types'

type MarkdownImageNode = {
  children?: MarkdownImageNode[]
  tagName?: string
  type: string
}

function renderSessionLink(
  href: string | undefined,
  children: ReactNode,
  sessionsById: ReadonlyMap<string, SessionLinkTarget>,
  onSelectSession?: (id: string) => void,
) {
  const sessionId = href?.match(
    /^https:\/\/watch-session\.invalid\/([0-9a-f-]+)$/i,
  )?.[1]
  if (sessionId === undefined) return null
  const session = sessionsById.get(sessionId.toLowerCase())
  return session === undefined ? (
    children
  ) : (
    <SessionLink onSelectSession={onSelectSession} session={session}>
      {children}
    </SessionLink>
  )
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

function isModifiedClick(event: MouseEvent<HTMLAnchorElement>) {
  return (
    event.button !== 0 ||
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey
  )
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
  children,
  ...props
}) => {
  const {
    sessionsById,
    onSelectSession,
    onSelectMessage,
    webUis,
    onOpenWebUi,
  } = useContext(MarkdownComponentContext)
  if (node?.tagName !== 'a') return null
  const sessionLink = renderSessionLink(
    href,
    children,
    sessionsById,
    onSelectSession,
  )
  const webUiLink = findWebUiLink(href, webUis)
  const linkedMarkdownImage =
    sessionLink === null &&
    href !== undefined &&
    href !== '' &&
    node.children.some(containsMarkdownImage)
  const handleMessageClick = (event: MouseEvent<HTMLAnchorElement>) => {
    selectMessageLink(event, href, onSelectMessage)
  }
  if (sessionLink === null && webUiLink !== null) {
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
    sessionLink ?? (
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
    )
  )
}

export const InlineMarkdownAnchor: NonNullable<Components['a']> = ({
  node,
  href,
  children,
}) => {
  const { sessionsById, onSelectSession } = useContext(MarkdownComponentContext)
  if (node?.tagName !== 'a') return null
  return (
    renderSessionLink(href, children, sessionsById, onSelectSession) ?? (
      <span className="markdown-link-text">{href ?? children}</span>
    )
  )
}
