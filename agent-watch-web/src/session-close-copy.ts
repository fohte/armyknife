import { sessionActionStatusLabel } from '#session-row-status'
import type { Session } from '#types'

export type SessionCloseCopy = {
  title: string
  description: string
  confirmLabel: string
  childNote?: string
}

// The agent itself has stopped and only its tasks are left.
export function isStoppedOnBackgroundTasks(session: Session) {
  return (
    session.category === 'waiting' && session.waitingForBackgroundTasks === true
  )
}

export function countRunningTasks(session: Session) {
  const { backgroundTasks = 0, subagents = 0 } = session.runningTaskCounts ?? {}
  return backgroundTasks + subagents
}

export function getSessionCloseState(session: Session) {
  return sessionActionStatusLabel(session)
}

export function waitingTodos(session: Session) {
  return (session.waitingItems ?? []).filter((item) => item.kind === 'Todo')
}

export function doneTodosSetAsideForLater(session: Session) {
  return (session.unlistedWaitingItems ?? []).filter(
    (item) => item.kind === 'Todo',
  )
}

export function hasDoneTodosSetAsideForLater(session: Session) {
  return session.category === 'done' && (session.todoLaterCount ?? 0) > 0
}

export function isWaitingForTodos(session: Session) {
  return (
    session.category === 'needs_action' &&
    session.kind === 'Todo' &&
    (session.waitingItems ?? []).some((item) => item.kind === 'Todo')
  )
}

export function getSessionCloseCopy(
  session: Session,
  runningCount = countRunningTasks(session),
  childCount = 0,
): SessionCloseCopy {
  if (childCount === 0) {
    return getBaseSessionCloseCopy(session, runningCount)
  }

  if (session.category === 'done') {
    const isSingleChild = childCount === 1
    return {
      title: isSingleChild
        ? 'Close with a child session still open?'
        : `Close with ${String(childCount)} child sessions still open?`,
      description: isSingleChild
        ? 'This session is done, but the session it started is still open. Close all also closes the sessions it started.'
        : 'This session is done, but the sessions it started are still open. Close all also closes the sessions they started.',
      confirmLabel: 'Close only this one',
    }
  }

  return {
    ...getBaseSessionCloseCopy(session, runningCount),
    confirmLabel: 'Close only this one',
    childNote:
      childCount === 1
        ? 'Close all also closes the sessions it started.'
        : 'Close all also closes the sessions they started.',
  }
}

function getBaseSessionCloseCopy(
  session: Session,
  runningCount: number,
): SessionCloseCopy {
  // Closing also stops the background tasks a waiting session left running.
  const isWaitingWithBackgroundTasks = isStoppedOnBackgroundTasks(session)
  if (isWaitingWithBackgroundTasks && session.canOpenInTerminal !== false) {
    return {
      title: 'Stop and close this session?',
      description:
        runningCount === 1
          ? 'This is still running. Closing stops it and ends the session.'
          : 'These are still running. Closing stops them and ends the session.',
      confirmLabel: 'Stop and close',
    }
  }

  if (isWaitingWithBackgroundTasks || session.category === 'in_progress') {
    const hasNoTerminalPane = session.canOpenInTerminal === false

    return {
      title: hasNoTerminalPane
        ? 'Close without stopping the work?'
        : 'Stop and close this session?',
      description: hasNoTerminalPane
        ? 'This session has no terminal pane to stop. Closing marks it ended, but the work in progress may continue.'
        : 'It is working now. Closing stops the work in progress and ends the session.',
      confirmLabel: hasNoTerminalPane ? 'Close session' : 'Stop and close',
    }
  }

  if (session.category === 'later') {
    return {
      title: 'Close this session?',
      description:
        'You set it aside for later. Closing ends the session, and it leaves Later.',
      confirmLabel: 'Close session',
    }
  }

  if (hasDoneTodosSetAsideForLater(session)) {
    const todoCount = session.todoLaterCount ?? 0
    return {
      title:
        todoCount === 1
          ? 'Close with a to-do left?'
          : `Close with ${String(todoCount)} to-dos left?`,
      description:
        todoCount === 1
          ? 'You set this to-do aside for later. Closing ends the session and withdraws it.'
          : 'You set these to-dos aside for later. Closing ends the session and withdraws them.',
      confirmLabel: 'Close session',
    }
  }

  if (isWaitingForTodos(session)) {
    const todos = waitingTodos(session)
    return {
      title:
        todos.length === 1
          ? 'Close before doing the to-do?'
          : 'Close before doing the to-dos?',
      description:
        todos.length === 1
          ? 'It is waiting for you to do this to-do. Closing ends the session and withdraws it.'
          : 'It is waiting for you to do these to-dos. Closing ends the session and withdraws them.',
      confirmLabel: 'Close session',
    }
  }

  if (
    session.category === 'needs_action' &&
    (session.kind === 'Stopped' ||
      session.kind === null ||
      session.kind === 'Todo')
  ) {
    return {
      title: 'Close this session?',
      description:
        'It stopped without asking you anything. Closing ends the session.',
      confirmLabel: 'Close session',
    }
  }

  switch (session.kind) {
    case 'Question':
      return {
        title: 'Close without answering?',
        description:
          'It is waiting for your answer to a question. Closing ends the session, and the question stays unanswered.',
        confirmLabel: 'Close session',
      }
    case 'Proposal':
      return {
        title: 'Close without choosing?',
        description:
          'It is waiting for you to choose a proposal. Closing ends the session.',
        confirmLabel: 'Close session',
      }
    case 'Approve':
      return {
        title: 'Close without allowing?',
        description:
          'It is waiting for permission to run a command. Closing ends the session without running it.',
        confirmLabel: 'Close session',
      }
    case 'Review':
      return {
        title: 'Close before reviewing?',
        description:
          'It is waiting for your review. Closing ends the session; the pull request stays open.',
        confirmLabel: 'Close session',
      }
    case 'Plan':
      return {
        title: 'Close without confirming the plan?',
        description:
          'It is waiting for you to confirm its plan. Closing ends the session before any of the plan is carried out.',
        confirmLabel: 'Close session',
      }
    case 'Error':
      return {
        title: 'Close with the error unresolved?',
        description:
          'Its last run failed. Closing ends the session without fixing the error.',
        confirmLabel: 'Close session',
      }
    default:
      return {
        title: 'Close this session?',
        description:
          'It is waiting for your next message. Closing ends the session.',
        confirmLabel: 'Close session',
      }
  }
}
