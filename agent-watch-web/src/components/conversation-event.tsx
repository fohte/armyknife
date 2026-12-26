import '#components/conversation-event.css'

import { Fragment, type ReactNode } from 'react'

import { formatMessageTime } from '#components/message-time'
import type { ChatItem, UntilDoneResult, UntilDoneTarget } from '#types'
import {
  untilDoneNamedTargets,
  untilDoneTargetGoal,
  untilDoneTargetHref,
  untilDoneTargetReference,
} from '#until-done-presentation'

// The text of a to-do answer recorded without its parts.
const TODO_ANSWER_TEXT =
  /^The user (rejected the to-do|marked the to-do as done): /

function targetLink(target: UntilDoneTarget, title: string, key?: string) {
  // Some saved waits and results carry a tq task's internal ID as its
  // reference, which says nothing to a reader.
  const showsReference = !(
    target.kind === 'tq_task' &&
    target.reference === target.id &&
    title !== '' &&
    title !== target.reference
  )
  return (
    <a
      className="chat-event-target"
      href={untilDoneTargetHref(target)}
      key={key}
      title={target.url ?? (showsReference ? target.reference : title)}
    >
      {showsReference && (
        <span className="chat-event-reference">
          {untilDoneTargetReference(target)}
        </span>
      )}
      {title === '' ? null : showsReference ? ` ${title}` : title}
    </a>
  )
}

function untilDoneSetText(targets: UntilDoneTarget[]) {
  return (
    <>
      Later until{' '}
      {targets.map((target, index) => {
        // A target whose title could not be looked up carries its reference or
        // URL there.
        const title =
          target.title === target.reference || target.title === target.url
            ? ''
            : target.title
        return (
          <Fragment key={`${target.id}-${String(index)}`}>
            {index > 0 && ', '}
            {targetLink(target, title)}
            {` ${untilDoneTargetGoal(target)}`}
          </Fragment>
        )
      })}
    </>
  )
}

function untilDoneResultText(text: string, result: UntilDoneResult) {
  const parts: ReactNode[] = []
  let cursor = 0
  for (const [index, target] of untilDoneNamedTargets(result).entries()) {
    if (target.state === 'waiting' || target.title.length === 0) continue
    const start = text.indexOf(target.title, cursor)
    if (start < 0) continue
    if (start > cursor) {
      parts.push(
        <span key={`text-${String(index)}`}>{text.slice(cursor, start)}</span>,
      )
    }
    parts.push(
      targetLink(target, target.title, `target-${target.id}-${String(index)}`),
    )
    cursor = start + target.title.length
  }
  if (cursor < text.length) {
    parts.push(<span key="text-end">{text.slice(cursor)}</span>)
  }
  return parts.length > 0 ? parts : text
}

export function ConversationEvent({
  message,
  now,
}: {
  message: Extract<ChatItem, { type: 'event' }>
  now?: Date
}) {
  const { targets, untilDoneResult } = message
  const untilDone = targets !== undefined || untilDoneResult !== undefined
  const todoAnswer =
    message.kind === 'armyknife' && TODO_ANSWER_TEXT.test(message.text)
  // A line that wraps shows the time after its text.
  const wraps = untilDone || todoAnswer
  const time = formatMessageTime(message.timestamp, now)
  const timeElement = <time dateTime={message.timestamp}>{time}</time>
  return (
    <div
      className="chat-event"
      data-failed={message.failed ? 'true' : undefined}
      data-kind={message.kind}
      data-until-done={untilDone ? 'true' : undefined}
      data-todo-answer={todoAnswer ? 'true' : undefined}
      // The text of a set line lacks what the line shows.
      title={targets === undefined ? message.text : undefined}
    >
      <span className="chat-event-text">
        {targets !== undefined
          ? untilDoneSetText(targets)
          : untilDoneResult !== undefined
            ? untilDoneResultText(message.text, untilDoneResult)
            : message.text}
        {/* Inline, so that the time wraps together with a long line. */}
        {wraps && time !== null && (
          <span className="chat-event-time"> · {timeElement}</span>
        )}
      </span>
      {!wraps && time !== null && (
        <>
          <span aria-hidden="true" className="chat-event-separator">
            ·
          </span>
          {timeElement}
        </>
      )}
    </div>
  )
}
