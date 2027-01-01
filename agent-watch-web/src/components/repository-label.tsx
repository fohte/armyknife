import '#components/repository-label.css'

import { type CSSProperties, useLayoutEffect, useRef, useState } from 'react'

import { HighlightedText } from '#components/highlighted-text'
import type { Range } from '#palette-search'
import { sliceMarked } from '#search-highlight'

export function RepositoryLabel({
  className,
  repository,
  ranges = [],
}: {
  className?: string | undefined
  repository: string
  // The characters of `repository` to highlight.
  ranges?: readonly Range[] | undefined
}) {
  const repositoryRef = useRef<HTMLSpanElement>(null)
  const measureRef = useRef<HTMLSpanElement>(null)
  const clippedAtAvailableWidthRef = useRef<number | null>(null)
  const [shortenOwner, setShortenOwner] = useState(false)
  const separator = repository.lastIndexOf('/')
  const isPlaceholder = repository === '—'
  const owner = separator < 0 ? '' : repository.slice(0, separator)
  const name = separator < 0 ? repository : repository.slice(separator + 1)
  const marked = { text: repository, ranges }
  const classNames = [
    'session-repo',
    className,
    isPlaceholder && 'is-placeholder',
    shortenOwner && 'is-owner-shortened',
  ].filter((value): value is string => typeof value === 'string')
  const repositoryNameStyle: CSSProperties & {
    '--session-repo-name-min-width': string
  } = {
    '--session-repo-name-min-width': `${String(Math.min(name.length, 10))}ch`,
  }

  useLayoutEffect(() => {
    const repositoryElement = repositoryRef.current
    const measureElement = measureRef.current
    if (
      repositoryElement === null ||
      measureElement === null ||
      owner.length === 0
    ) {
      return
    }

    clippedAtAvailableWidthRef.current = null
    const ownerElement = repositoryElement.querySelector<HTMLElement>(
      '.session-repo-owner',
    )
    const ownerSeparatorElement = repositoryElement.querySelector<HTMLElement>(
      '.session-repo-owner-separator',
    )
    let active = true
    const update = () => {
      if (!active) return
      const parentElement = repositoryElement.closest<HTMLElement>(
        '.session-repo-line, .session-meta-line',
      )
      const branchElement =
        parentElement?.classList.contains('session-repo-line') === true
          ? parentElement.querySelector<HTMLElement>('.session-branch')
          : null
      const branchContainer =
        branchElement?.closest<HTMLElement>(
          '.conversation-worktree-path-trigger',
        ) ?? branchElement
      const separatorElement =
        branchContainer?.previousElementSibling instanceof HTMLElement
          ? branchContainer.previousElementSibling
          : null
      const columnGap =
        parentElement === null
          ? 0
          : Number.parseFloat(getComputedStyle(parentElement).columnGap) || 0
      const branchMinimumWidth =
        branchElement === null
          ? 0
          : Number.parseFloat(getComputedStyle(branchElement).minWidth) || 0
      const parentStyle =
        parentElement === null ? null : getComputedStyle(parentElement)
      const parentPadding =
        parentStyle === null
          ? 0
          : (Number.parseFloat(parentStyle.paddingLeft) || 0) +
            (Number.parseFloat(parentStyle.paddingRight) || 0)
      const isRepositoryLine =
        parentElement?.classList.contains('session-repo-line') === true
      const isMetaLine =
        parentElement?.classList.contains('session-meta-line') === true
      const ownerPrefixIsClipped =
        (ownerElement !== null &&
          ownerElement.scrollWidth > ownerElement.clientWidth) ||
        (ownerSeparatorElement !== null &&
          ownerSeparatorElement.scrollWidth > ownerSeparatorElement.clientWidth)
      const repositoryLineItem =
        parentElement === null
          ? null
          : Array.from(parentElement.children).find((child) =>
              child.contains(repositoryElement),
            )
      const metaSiblings = isMetaLine
        ? Array.from(parentElement.children).filter(
            (child): child is HTMLElement =>
              child instanceof HTMLElement && child !== repositoryLineItem,
          )
        : []
      const metaSiblingWidth = metaSiblings.reduce((width, sibling) => {
        if (sibling.classList.contains('session-task')) {
          const taskTitle = sibling.querySelector<HTMLElement>(
            '.session-task-title',
          )
          const taskReference = sibling.querySelector<HTMLElement>(
            '.session-task-reference',
          )
          if (taskTitle !== null && taskReference !== null) {
            const taskGap =
              Number.parseFloat(getComputedStyle(sibling).columnGap) || 0
            return (
              width +
              taskTitle.scrollWidth +
              taskReference.getBoundingClientRect().width +
              taskGap
            )
          }
        }
        return width + Math.max(sibling.clientWidth, sibling.scrollWidth)
      }, 0)
      const metaGapCount = metaSiblings.length
      const availableWidth = isRepositoryLine
        ? parentElement.clientWidth -
          parentPadding -
          branchMinimumWidth -
          (separatorElement?.getBoundingClientRect().width ?? 0) -
          (branchElement === null ? 0 : columnGap * 2)
        : isMetaLine
          ? parentElement.clientWidth -
            parentPadding -
            metaSiblingWidth -
            columnGap * metaGapCount
          : repositoryElement.clientWidth
      if (ownerPrefixIsClipped) {
        clippedAtAvailableWidthRef.current = Math.max(
          clippedAtAvailableWidthRef.current ?? 0,
          availableWidth,
        )
      }
      const isOwnerShortened =
        repositoryElement.classList.contains('is-owner-shortened')
      const isStillAtClippedWidth =
        isOwnerShortened &&
        clippedAtAvailableWidthRef.current !== null &&
        availableWidth <= clippedAtAvailableWidthRef.current
      const repositoryWidth = measureElement.getBoundingClientRect().width
      const shouldShorten =
        ownerPrefixIsClipped ||
        repositoryWidth > availableWidth + (isOwnerShortened ? 0 : 1) ||
        isStillAtClippedWidth
      if (!shouldShorten) clippedAtAvailableWidthRef.current = null
      setShortenOwner(shouldShorten)
    }

    update()
    const observer = new ResizeObserver(update)
    observer.observe(repositoryElement)
    const lineElement = repositoryElement.closest<HTMLElement>(
      '.session-repo-line, .session-meta-line',
    )
    if (lineElement !== null) {
      observer.observe(lineElement)
      for (const sibling of lineElement.children) {
        if (
          sibling instanceof HTMLElement &&
          !sibling.contains(repositoryElement)
        ) {
          observer.observe(sibling)
        }
      }
    }
    if (ownerElement !== null) observer.observe(ownerElement)
    if (ownerSeparatorElement !== null) observer.observe(ownerSeparatorElement)
    const rowElement = repositoryElement.closest('.session-row-content')
    if (rowElement !== null) {
      observer.observe(rowElement)
    }
    document.fonts.addEventListener('loadingdone', update)
    return () => {
      active = false
      observer.disconnect()
      document.fonts.removeEventListener('loadingdone', update)
    }
  }, [owner, repository])

  return (
    <span
      ref={repositoryRef}
      className={classNames.join(' ')}
      title={repository}
    >
      <span className="session-repo-label">
        {owner.length > 0 ? (
          <>
            <span className="session-repo-owner">
              {shortenOwner ? (
                '…'
              ) : (
                <HighlightedText marked={sliceMarked(marked, 0, separator)} />
              )}
            </span>
            <span aria-hidden="true" className="session-repo-owner-separator">
              <HighlightedText
                marked={sliceMarked(marked, separator, separator + 1)}
              />
            </span>
          </>
        ) : null}
        <span className="session-repo-name" style={repositoryNameStyle}>
          <HighlightedText marked={sliceMarked(marked, separator + 1)} />
        </span>
      </span>
      {owner.length > 0 ? (
        <span
          ref={measureRef}
          aria-hidden="true"
          className="session-repo-measure"
        >
          {repository}
        </span>
      ) : null}
    </span>
  )
}

export function BranchLabel({
  branch,
  title = branch,
  ranges = [],
}: {
  branch: string
  title?: string | null | undefined
  ranges?: readonly Range[] | undefined
}) {
  return (
    <span className="session-branch" title={title ?? undefined}>
      <HighlightedText marked={{ text: branch, ranges }} />
    </span>
  )
}
