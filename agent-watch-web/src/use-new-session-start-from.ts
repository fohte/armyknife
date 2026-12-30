import { useCallback, useEffect, useRef, useState } from 'react'

import {
  getStartFromBranches,
  getStartFromPullRequests,
} from '#new-session-api'
import type {
  NewSessionStartFrom,
  StartFromBranch,
  StartFromLoadStatus,
  StartFromPullRequest,
} from '#new-session-start-from-model'

type DirectoryData<T> = {
  directory: string | null
  status: StartFromLoadStatus
  value: T
}

const emptyBranches: StartFromBranch[] = []
const emptyPullRequests: StartFromPullRequest[] = []

export function useNewSessionStartFrom(
  directory: string | null,
  selected: NewSessionStartFrom,
  onSelect: (selection: NewSessionStartFrom) => void,
) {
  const [isOpen, setIsOpen] = useState(false)
  const [query, setQuery] = useState('')
  const [activeKey, setActiveKey] = useState<string | null>(null)
  const [branchData, setBranchData] = useState<
    DirectoryData<StartFromBranch[]>
  >({ directory: null, status: 'idle', value: emptyBranches })
  const [pullRequestData, setPullRequestData] = useState<
    DirectoryData<StartFromPullRequest[]>
  >({ directory: null, status: 'idle', value: emptyPullRequests })
  const branchRequest = useRef(0)
  const pullRequestRequest = useRef(0)

  const loadBranches = useCallback((path: string) => {
    const request = branchRequest.current + 1
    branchRequest.current = request
    setBranchData((current) => ({
      directory: path,
      status: 'loading',
      value: current.directory === path ? current.value : emptyBranches,
    }))
    void getStartFromBranches(path).match(
      (branches) => {
        if (branchRequest.current !== request) return
        setBranchData({ directory: path, status: 'loaded', value: branches })
      },
      (error) => {
        if (branchRequest.current !== request) return
        console.warn('Failed to load branches', error)
        setBranchData({
          directory: path,
          status: 'failed',
          value: emptyBranches,
        })
      },
    )
  }, [])

  const loadPullRequests = useCallback((path: string) => {
    const request = pullRequestRequest.current + 1
    pullRequestRequest.current = request
    setPullRequestData((current) => ({
      directory: path,
      status: 'loading',
      value: current.directory === path ? current.value : emptyPullRequests,
    }))
    void getStartFromPullRequests(path).match(
      (pullRequests) => {
        if (pullRequestRequest.current !== request) return
        setPullRequestData({
          directory: path,
          status: 'loaded',
          value: pullRequests,
        })
      },
      (error) => {
        if (pullRequestRequest.current !== request) return
        console.warn('Failed to load pull requests', error)
        setPullRequestData({
          directory: path,
          status: 'failed',
          value: emptyPullRequests,
        })
      },
    )
  }, [])

  useEffect(() => {
    if (
      isOpen ||
      directory === null ||
      selected.kind === 'new-worktree' ||
      selected.kind === 'no-worktree'
    )
      return
    if (branchData.directory === directory && branchData.status !== 'idle')
      return
    loadBranches(directory)
  }, [
    branchData.directory,
    branchData.status,
    directory,
    isOpen,
    loadBranches,
    selected,
  ])

  const open = useCallback(() => {
    setQuery('')
    setActiveKey(null)
    if (directory !== null) {
      loadBranches(directory)
      loadPullRequests(directory)
    }
    setIsOpen(true)
  }, [directory, loadBranches, loadPullRequests])

  const close = useCallback(() => {
    setQuery('')
    setIsOpen(false)
  }, [])

  const select = useCallback(
    (selection: NewSessionStartFrom) => {
      onSelect(selection)
    },
    [onSelect],
  )

  const retryPullRequests = useCallback(() => {
    if (directory !== null) loadPullRequests(directory)
  }, [directory, loadPullRequests])

  return {
    activeKey,
    branches:
      branchData.directory === directory && branchData.status === 'loaded'
        ? branchData.value
        : emptyBranches,
    branchesStatus:
      branchData.directory === directory ? branchData.status : 'idle',
    isOpen,
    open,
    close,
    pullRequests:
      pullRequestData.directory === directory &&
      pullRequestData.status === 'loaded'
        ? pullRequestData.value
        : emptyPullRequests,
    pullRequestsStatus:
      pullRequestData.directory === directory ? pullRequestData.status : 'idle',
    query,
    retryPullRequests,
    select,
    setActiveKey,
    setQuery,
  }
}
