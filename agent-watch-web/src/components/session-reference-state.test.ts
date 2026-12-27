import { expect, it } from 'vitest'

import {
  sessionBubbleIcon,
  sessionReferenceState,
} from '#components/session-reference-state'

const dots = `${sessionBubbleIcon}M8 10h.01M12 10h.01M16 10h.01`
const question = `${sessionBubbleIcon}M10 7.5a2.2 2.2 0 1 1 3 2c-.7.3-1 .7-1 1.2M12 13.5h.01`
const exclamation = `${sessionBubbleIcon}M12 6.5v4M12 13.5h.01`

const working = 'var(--aw-color-working)'
const warning = 'var(--aw-color-warning)'
const error = 'var(--aw-color-error)'
const gray = 'var(--aw-color-neutral)'

it.each([
  ['in_progress', null, dots, working, 'Working'],
  ['in_progress', 'Question', dots, working, 'Working'],
  ['needs_action', 'Question', question, warning, 'Question'],
  ['needs_action', 'Approve', question, warning, 'Approve'],
  ['needs_action', 'Review', question, warning, 'Review'],
  ['needs_action', 'Plan', question, warning, 'Plan'],
  ['later', 'Proposal', sessionBubbleIcon, gray, 'Later'],
  ['needs_action', 'Error', exclamation, error, 'Error'],
  ['needs_action', 'Stopped', sessionBubbleIcon, gray, 'Stopped'],
  ['later', null, sessionBubbleIcon, gray, 'Later'],
  ['needs_action', 'Todo', sessionBubbleIcon, gray, 'To-do'],
  ['waiting', 'Question', sessionBubbleIcon, gray, 'Waiting'],
  ['done', null, sessionBubbleIcon, gray, 'Done'],
])('shows %s session of kind %s', (category, kind, icon, color, label) => {
  expect(sessionReferenceState({ category, kind })).toEqual({
    icon,
    color,
    label,
  })
})
