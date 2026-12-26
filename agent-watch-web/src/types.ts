import type { ReviewDocumentSummary } from '#components/review-document-summary'

type SessionCategory =
  'needs_action' | 'later' | 'waiting' | 'in_progress' | 'done' | (string & {})

type SessionKind =
  | 'Question'
  | 'Approve'
  | 'Review'
  | 'Error'
  | 'Plan'
  | 'Proposal'
  | 'Todo'
  | 'Stopped'
  | (string & {})

export type JsonValue =
  null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue }

export type SessionTask = {
  id: string
  number: number
  title: string
  priority: number | null
  // The rank of the priority in the order configured in tq.
  priorityOrder?: number
  isClosed?: boolean
  updatedAt?: string | null
}

export type PullRequest = {
  number: number
  state: 'Open' | 'Closed' | 'Merged' | (string & {})
  owner?: string
  repo?: string
  title?: string
  url?: string
  headSha?: string | null
  mergeable?: 'MERGEABLE' | 'CONFLICTING' | 'UNKNOWN'
  ciState?: 'Waiting' | 'InProgress' | 'Successful' | 'Failed' | 'Unknown'
  isCurrentBranch?: boolean
  closedAt?: string
  // Set in the session list only, under one session per pull request.
  readyToMergeSince?: string
}

export type PullRequestCondition = 'merged' | 'approved'

export type UntilDoneTarget = {
  id: string
  kind: 'tq_task' | 'github_issue' | 'github_pull_request'
  reference: string
  title: string
  url: string | null
  state: 'waiting' | 'resolved' | 'failed'
  // Only for pull requests. A target without it waits for a merge.
  // `changes_requested` and `not_found` are not conditions to wait for: they mark a pull
  // request whose review ends the wait, and one that does not exist.
  condition?: PullRequestCondition | 'changes_requested' | 'not_found'
}

export type UntilDone = {
  waiting: boolean
  taskId?: string
  targets: UntilDoneTarget[]
}

export type UntilDoneResult = {
  outcome: 'resumed' | 'failed'
  taskId: string
  targets: UntilDoneTarget[]
  occurredAt: string
  reason?: string
}

type ParentSession = {
  id: string
  title: string | null
}

/** The work type icon the server resolved from the armyknife config. */
export type WorkTypeDisplay = {
  icon: string
  /** `#rrggbb`, or null for a terminal color that has no fixed value here. */
  color: string | null
}

export type WaitingItem = {
  kind: SessionKind
  since: string
  title?: string
  seq?: number
  requestId?: string
  tool?: string
  // The draft under review.
  document?: Pick<ReviewDocumentSummary, 'id' | 'kind' | 'target'>
}

export type Session = {
  id: string
  launchId?: string | null
  engine?: 'claude' | 'codex'
  workType?: string | null
  workTypeNavLabel?: string | null
  workTypeDisplay?: WorkTypeDisplay | null
  category: SessionCategory
  isEnded?: boolean
  isArchived?: boolean
  isClosed?: boolean
  // Set by the app on a session looked up because the session list lacks it.
  isUnlisted?: boolean
  isSweepSignaled?: boolean
  isPaused: boolean
  restartWhenIdle?: boolean
  // 'working' means the main turn is running. Background tasks alone leave it 'stopped'.
  activityStatus?: 'working' | 'waiting' | 'stopped'
  waitingReason?: string | null
  waitingForBackgroundTasks?: boolean
  // Absent when nothing is running.
  runningTaskCounts?: { backgroundTasks: number; subagents: number }
  isCompacting?: boolean
  categoryWhenNotLater?: SessionCategory
  kind: SessionKind | null
  title: string
  preview: string | null
  updatedAt?: string
  elapsedSeconds: number
  unread: boolean
  task: SessionTask | null
  tasks?: SessionTask[]
  repo: string
  vibeMode?: VibeMode
  branch?: string | null
  worktreePath?: string | null
  canOpenInTerminal?: boolean
  project: string
  parent: ParentSession | null
  hasSessionTree?: boolean
  ancestorSessionIds: string[]
  pullRequest: PullRequest | null
  pullRequests?: PullRequest[]
  critUrl?: string | null
  isWaitingForCritReview?: boolean
  webUis?: { name: string; url: string; exposedUrl?: string | null }[]
  reviewDocumentIds?: string[]
  laterUntil?: string | null
  isToday?: boolean
  todoLaterCount?: number
  todoLaterTitle?: string | null
  pendingCardRevision?: string
  untilDone?: UntilDone
  untilDoneResult?: UntilDoneResult
  untilDoneNeedsAction?: boolean
  // What the session waits on by itself (`a agent status set --until`), while it is stopped on it.
  agentWait?: { targets: UntilDoneTarget[] }
  waitingItems?: WaitingItem[]
  // Still waited for, but not to be listed.
  unlistedWaitingItems?: WaitingItem[]
}

export type SessionTreeNode = {
  id: string
  parentId: string | null
  engine?: 'claude' | 'codex'
  workType?: string | null
  workTypeDisplay?: WorkTypeDisplay | null
  category: SessionCategory
  isActive: boolean
  kind: SessionKind | null
  title: string
  preview: string | null
  elapsedSeconds: number
  task: SessionTask | null
  repo: string
  vibeMode: VibeMode
  pullRequest: PullRequest | null
  pullRequests?: PullRequest[]
}

export type SessionLinkTarget = Pick<Session, 'id' | 'repo'> & {
  task:
    | (Pick<SessionTask, 'number'> & Partial<Pick<SessionTask, 'priority'>>)
    | null
} & {
  title?: Session['title'] | undefined
  category?: Session['category'] | undefined
  kind?: Session['kind'] | undefined
  preview?: Session['preview'] | undefined
  elapsedSeconds?: Session['elapsedSeconds'] | undefined
  isEnded?: Session['isEnded'] | undefined
  // Present only for a closed or finished session: its last update, or null if
  // that time is unknown.
  endedAt?: string | null | undefined
}

export type TodoResolutionRecord = {
  seq: number
  title: string
  resolution: 'completed' | 'rejected'
  comment: string | null
}

export type ProposalAnswerRecord = {
  seq: number
  title: string
  // Null when none of the options fit.
  choice: string | null
  comment: string | null
  // The attached files that are not images.
  files?: string[]
}

export type ChatItem =
  | {
      type: 'user'
      id?: string
      text: string
      // Set when the message answers a proposal.
      proposalAnswer?: ProposalAnswerRecord
      rewindId?: string
      queuedPromptId?: string
      from?: string
      timestamp?: string
    }
  | {
      type: 'queued_user'
      content: UserContentPart[]
      queuedPromptId?: string
      // The server keeps the message until the turn ends.
      whenIdle?: boolean
      // Kept because the turn failed, until the next one finishes.
      turnFailed?: boolean
      // Set only on the stand-in shown until the server has the message.
      sending?: boolean
      undelivered?: boolean
      from?: string
      timestamp?: string
    }
  | {
      type: 'user_with_content'
      id?: string
      content: UserContentPart[]
      rewindId?: string
      queuedPromptId?: string
      from?: string
      timestamp?: string
    }
  | {
      type: 'peer'
      direction: 'from' | 'to'
      session_id: string
      session_title?: string
      content: UserContentPart[]
      timestamp?: string
      failed?: boolean
    }
  | {
      type: 'subagent_report'
      agent_id: string
      agent_name: string
      description?: string
      text: string
      timestamp?: string
    }
  | {
      type: 'event'
      kind: 'armyknife' | 'compact_boundary' | 'system' | 'hook'
      text: string
      failed: boolean
      timestamp?: string
      untilDoneResult?: UntilDoneResult
      targets?: UntilDoneTarget[]
      setAt?: string
      todo?: TodoResolutionRecord
      // Names of the attachments of a to-do answer that are not images.
      files?: string[]
    }
  | {
      type: 'file_attachment'
      files: {
        name: string
        source: string
        size: number
        isImage: boolean
        previewType:
          | 'image'
          | 'markdown'
          | 'text'
          | 'video'
          | 'audio'
          | 'pdf'
          | 'html'
          | 'download'
        available: boolean
      }[]
      caption: string | null
      timestamp?: string
    }
  | { type: 'assistant'; id?: string; text: string; timestamp?: string }
  | {
      type: 'narration'
      text: string
      thinkingDurationMs?: number
      timestamp?: string
    }
  | { type: 'thinking'; text: string; thinkingDurationMs?: number }
  | {
      type: 'tool_summary'
      summary: string
      operations?: ToolOperation[]
      items?: ToolGroupItem[]
      timestamp?: string
    }
  | {
      type: 'tool_in_progress'
      tool: string
      target?: string
      items?: ToolGroupItem[]
      rest?: Rest
    }
  | {
      type: 'question'
      requestId?: string
      cancelled?: boolean
      questions: QuestionPrompt[]
      timestamp?: string
    }
  | {
      type: 'proposal'
      seq: number
      title: string
      summary: string | null
      options: ProposalOption[]
      answer: ProposalAnswer | null
      resolved: boolean
      resolution: 'withdrawn' | null
      createdAt?: string
      sessionEndedAt?: string
      comment: string | null
      sourceSession?: { id: string; title: string }
    }
  | {
      type: 'todo'
      seq: number
      title: string
      detail: string | null
      folded?: boolean
      addedFolded?: boolean
      completed: boolean
      resolution: 'completed' | 'rejected' | 'withdrawn' | null
      createdAt?: string
      sessionEndedAt?: string
      comment: string | null
      sourceSession?: { id: string; title: string }
    }
  | {
      type: 'permission'
      requestId?: string
      tool: string
      description: string
      command?: string
      items?: ToolGroupItem[]
    }
  | {
      type: 'permission_denied'
      seq: number
      toolUseId?: string
      tool: string
      inputSummary: string
      command?: string
      reason: string | null
      retryable: boolean
      resolved: boolean
      resolution: 'approved' | 'dismissed' | null
    }

type QuestionChoice = {
  label: string
  description?: string
}

export type QuestionPrompt = {
  header?: string
  question: string
  choices: QuestionChoice[]
  multi_select: boolean
  answer: string | null
}

export type ProposalOption = {
  label: string
  description: string | null
  pros: string[]
  cons: string[]
  recommended: boolean
}

export type ProposalAnswer = {
  choice: number | null
  comment: string | null
}

export type UserContentPart =
  | { type: 'text'; text: string }
  | { type: 'image'; source: string; available: boolean }
  | { type: 'file'; name: string }

// A timed wait the agent put itself into. `until` is only the planned end: a
// user message ends it earlier, and it can still be reported after that time.
export type Rest = {
  since: string
  until: string
}

// A rest among the conversation's tool calls. `resting` has no recorded end, so
// it is cut off once the session's turn is no longer running.
export type RestPeriod =
  | { state: 'resting'; since: string; until: string }
  | { state: 'completed' | 'interrupted'; since: string; endedAt: string }
  | { state: 'cut_off'; since: string }

export type ToolOperation = {
  tool: string
  target?: string
  failed?: boolean
  failure?: ToolFailure
}

export type ToolFailure =
  | { type: 'failed'; title: string; reason?: string; output?: string }
  | { type: 'denied'; title: string; reason?: string }

export type ToolGroupItem =
  | ({ type: 'rest' } & RestPeriod)
  | { type: 'thinking'; text: string; thinkingDurationMs?: number }
  | {
      type: 'tool_use'
      tool: string
      target?: string
      failed: boolean
      failure?: ToolFailure
    }

export type BackgroundTask = {
  id: string
  description: string
  elapsedSeconds: number
  kind: 'subagent' | 'background_task'
  agentType?: string
}

export type SkillSuggestion = {
  name: string
  description: string
}

// How a permission request of the session ended.
export type SettledPermission = {
  requestId: string
  outcome: 'approved' | 'rejected' | 'no answer'
  settledAt: string
}

export type ConversationResponse = {
  messages: ChatItem[]
  settledPermissions?: SettledPermission[]
  pendingDescendantCards?: PendingCard[]
  messageImageSources?: Record<string, Record<string, string | null>>
  confirmedQueuedPromptIds?: string[]
  backgroundTasks: BackgroundTask[]
  vibeMode?: VibeMode
  skills?: SkillSuggestion[]
  epoch?: string
  olderCursor?: string
  newerCount?: number
  epochReset?: boolean
  start: number
  total: number
  stableStart?: number | undefined
  stableEnd?: number | undefined
  stableDigest?: string | undefined
  hasUnansweredProposal: boolean
  activeQuestionIndex: number | null
}

export type PendingCard = {
  sessionId: string
  sessionTitle: string
  own?: boolean
  item: Extract<ChatItem, { type: 'proposal' | 'todo' }> & {
    createdAt: string
  }
  imageSources?: Record<string, string | null>
}

export type VibeMode =
  // `parentTitle`: an ancestor that keeps vibe mode on after it is turned off here.
  | { mode: 'enabled'; parentTitle?: string }
  | { mode: 'inherited'; parentTitle: string }
  | { mode: 'disabled' }
  | { mode: 'repo_disabled' }

export type SessionActions = {
  message: boolean
  answerQuestion: boolean
  resume?: boolean
  startup?: 'pending' | 'stuck'
  startupAt?: string
  resumeDisabledReason?: 'noTmux' | 'workingDirectoryMissing'
  restart?: boolean
  permission?: { approve: boolean; reject: boolean }
  interrupt: boolean
  openInTerminal: boolean
  rewind: boolean
}

export type RewindMode = 'conversation_and_code' | 'conversation' | 'code'

export type OpenInTerminalStatus =
  | { state: 'sending' }
  | { state: 'success' }
  | { state: 'error'; message: string }
  | null

export type SessionsResponse = {
  revision: number
  sessions: Session[]
}
