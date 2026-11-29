import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { BranchLabel, RepositoryLabel } from '#components/repository-label'
import { SessionRow } from '#components/session-row'
import type { Session } from '#types'

let container: HTMLDivElement
let frame: HTMLDivElement
let line: HTMLDivElement
let root: Root | null = null

function renderRepositoryLabel(repository: string) {
  root = createRoot(frame)
  act(() => {
    root?.render(
      <div
        className="session-meta-line"
        style={{ display: 'flex', overflow: 'hidden', width: '100%' }}
      >
        <RepositoryLabel repository={repository} />
      </div>,
    )
  })
  line =
    frame.querySelector<HTMLDivElement>('.session-meta-line') ??
    document.createElement('div')
}

async function resizeFrame(width: string) {
  await act(async () => {
    frame.style.width = width
    await new Promise<void>((resolve) => {
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          resolve()
        })
      })
    })
  })
}

function repositorySnapshot() {
  const repository = line.querySelector<HTMLElement>('.session-repo')
  const measure = line.querySelector<HTMLElement>('.session-repo-measure')
  const repositoryWidth = measure?.getBoundingClientRect().width ?? 0
  const availableWidth = line.clientWidth
  return {
    text: repository?.querySelector('.session-repo-label')?.textContent,
    title: repository?.title,
    ownerShortened: repository?.classList.contains('is-owner-shortened'),
    pathExceedsAvailableWidthByAtMostOnePixel:
      repositoryWidth > availableWidth && repositoryWidth <= availableWidth + 1,
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  frame = document.createElement('div')
  frame.style.width = '600px'
  line = document.createElement('div')
  frame.append(line)
  container.append(frame)
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shortens the owner before the repository name when the line narrows', async () => {
  renderRepositoryLabel('sample-platform/request-processing-service')
  await resizeFrame('600px')
  const wideSnapshot = repositorySnapshot()
  await resizeFrame('200px')
  const narrowSnapshot = repositorySnapshot()
  await resizeFrame('600px')

  const snapshots = () => [wideSnapshot, narrowSnapshot, repositorySnapshot()]
  expect(snapshots()).toEqual([
    {
      text: 'sample-platform/request-processing-service',
      title: 'sample-platform/request-processing-service',
      ownerShortened: false,
    },
    {
      text: '…/request-processing-service',
      title: 'sample-platform/request-processing-service',
      ownerShortened: true,
    },
    {
      text: 'sample-platform/request-processing-service',
      title: 'sample-platform/request-processing-service',
      ownerShortened: false,
    },
  ])
})

const clippedOwnerSession: Session = {
  id: 'sample-session',
  category: 'needs_action',
  engine: 'codex',
  workType: 'development',
  isPaused: false,
  kind: 'Question',
  title: 'Keep the repository path visible',
  preview: null,
  elapsedSeconds: 120,
  unread: false,
  task: null,
  tasks: [],
  repo: 'sample-team/service',
  branch: '',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

it('shortens a clipped owner within the one-pixel repository fit tolerance', async () => {
  root = createRoot(frame)
  act(() => {
    root?.render(<SessionRow session={clippedOwnerSession} density="full" />)
  })
  await resizeFrame('1100px')

  const repository = frame.querySelector<HTMLElement>('.session-repo')
  const repositoryMeasure = frame.querySelector<HTMLElement>(
    '.session-repo-measure',
  )
  const repositoryOwner = frame.querySelector<HTMLElement>(
    '.session-repo-owner',
  )
  const repositoryOwnerSeparator = frame.querySelector<HTMLElement>(
    '.session-repo-owner-separator',
  )
  const metaLine = repository?.parentElement ?? null
  if (
    repository === null ||
    repositoryMeasure === null ||
    repositoryOwner === null ||
    repositoryOwnerSeparator === null ||
    metaLine === null
  ) {
    throw new Error('The full row repository details were not rendered')
  }

  const metaLineStyle = getComputedStyle(metaLine)
  const metaSiblings = Array.from(metaLine.children).filter(
    (child): child is HTMLElement =>
      child instanceof HTMLElement && child !== repository,
  )
  const metaSiblingWidth = metaSiblings.reduce(
    (width, sibling) =>
      width + Math.max(sibling.clientWidth, sibling.scrollWidth),
    0,
  )
  const parentPadding =
    (Number.parseFloat(metaLineStyle.paddingLeft) || 0) +
    (Number.parseFloat(metaLineStyle.paddingRight) || 0)
  const columnGap = Number.parseFloat(metaLineStyle.columnGap) || 0
  const availableWidth = () =>
    metaLine.clientWidth -
    parentPadding -
    metaSiblingWidth -
    columnGap * metaSiblings.length
  const repositoryWidth = repositoryMeasure.getBoundingClientRect().width
  const targetAvailableWidth = Math.ceil(repositoryWidth) - 1
  const targetFrameWidth =
    Number.parseFloat(frame.style.width) +
    targetAvailableWidth -
    availableWidth()

  await resizeFrame(`${String(targetFrameWidth)}px`)

  const rowSnapshot = () => ({
    repositoryIsWithinToleranceButDoesNotFit:
      repositoryWidth > availableWidth() &&
      repositoryWidth <= availableWidth() + 1,
    repository: repository.querySelector('.session-repo-label')?.textContent,
    repositoryTitle: repository.title,
    owner: repositoryOwner.textContent,
    ownerVisible: repositoryOwner.getBoundingClientRect().width > 0,
    ownerSeparatorVisible:
      repositoryOwnerSeparator.getBoundingClientRect().width > 0,
  })
  const narrowSnapshot = rowSnapshot()
  await resizeFrame('1100px')

  const snapshots = () => [narrowSnapshot, rowSnapshot()]
  expect(snapshots()).toEqual([
    {
      repositoryIsWithinToleranceButDoesNotFit: true,
      repository: 'sample-team/service',
      repositoryTitle: 'sample-team/service',
      owner: '…',
      ownerVisible: true,
      ownerSeparatorVisible: true,
    },
    {
      repositoryIsWithinToleranceButDoesNotFit: false,
      repository: 'sample-team/service',
      repositoryTitle: 'sample-team/service',
      owner: 'sample-team',
      ownerVisible: true,
      ownerSeparatorVisible: true,
    },
  ])
})

it('lets the repository placeholder shrink beside a branch label', () => {
  root = createRoot(frame)
  act(() => {
    root?.render(
      <div className="session-repo-line" style={{ display: 'flex' }}>
        <RepositoryLabel repository="—" />
        <span className="session-branch-separator" aria-hidden="true">
          ⑂
        </span>
        <BranchLabel branch="feature/sample-change" />
      </div>,
    )
  })
  line =
    frame.querySelector<HTMLDivElement>('.session-repo-line') ??
    document.createElement('div')

  const repository = line.querySelector<HTMLElement>('.session-repo')
  const repositoryLabel = line.querySelector<HTMLElement>('.session-repo-label')
  const repositoryName = line.querySelector<HTMLElement>('.session-repo-name')
  const branch = line.querySelector<HTMLElement>('.session-branch')

  const snapshot = () => ({
    repositoryText: repositoryLabel?.textContent,
    repositoryTitle: repository?.title,
    repositoryMinimumWidth:
      repository === null ? null : getComputedStyle(repository).minWidth,
    labelMinimumWidth:
      repositoryLabel === null
        ? null
        : getComputedStyle(repositoryLabel).minWidth,
    nameMinimumWidth:
      repositoryName === null
        ? null
        : getComputedStyle(repositoryName).minWidth,
    branchText: branch?.textContent,
    branchTitle: branch?.title,
  })
  expect(snapshot()).toEqual({
    repositoryText: '—',
    repositoryTitle: '—',
    repositoryMinimumWidth: '0px',
    labelMinimumWidth: '0px',
    nameMinimumWidth: '0px',
    branchText: 'feature/sample-change',
    branchTitle: 'feature/sample-change',
  })
})
