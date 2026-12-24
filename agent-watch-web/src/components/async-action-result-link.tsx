import '#components/reference-link.css'

import { useContext, useEffect } from 'react'

import type { AsyncActionResult } from '#async-action-model'
import {
  issueStates,
  pullRequestStates,
  unknownGithubState,
} from '#components/item-reference-state'
import { ReferenceIcon } from '#components/reference-icon'
import { useReference } from '#reference-store'
import { ReferencedItemsContext } from '#referenced-items'

// Looks like a reference in a message, but stays a link to the given URL while
// the item is unknown, and has no card.
export function AsyncActionResultLink({
  result: { reference, url },
}: {
  result: AsyncActionResult
}) {
  const store = useContext(ReferencedItemsContext)?.github
  const lookup = useReference(store, reference)
  useEffect(() => {
    store?.request([reference])
  }, [store, reference])
  const item = lookup?.status === 'found' ? lookup.value : undefined
  const state =
    item === undefined
      ? unknownGithubState
      : item.kind === 'issue'
        ? issueStates[item.state]
        : pullRequestStates[item.state]
  return (
    <a
      className="reference-link async-action-result-link"
      href={url}
      target="_blank"
      rel="noopener noreferrer"
    >
      <span className="async-action-result-reference">
        <ReferenceIcon
          className="reference-link-icon"
          path={state.icon}
          color={state.color}
          label={state.label}
        />
        <span className="reference-link-identifier">{reference}</span>
      </span>
      {item === undefined ? null : ` ${item.title}`}
    </a>
  )
}
