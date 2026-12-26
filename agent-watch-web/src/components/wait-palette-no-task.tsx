import '#components/wait-palette.css'
import '#components/wait-palette-task.css'

import { type RefObject } from 'react'

import type { WaitPaletteTaskSetup } from '#components/wait-palette-types'

type WaitPaletteNoTaskProps = {
  sessionTitle: string
  repo: string
  failure: WaitPaletteTaskSetup['failure']
  unlinkedTaskNumber: number | null
  createRef?: RefObject<HTMLButtonElement | null>
  linkRef?: RefObject<HTMLButtonElement | null>
  onCreate: () => void
  onOpenList: () => void
}

export function WaitPaletteNoTask({
  sessionTitle,
  repo,
  failure,
  unlinkedTaskNumber,
  createRef,
  linkRef,
  onCreate,
  onOpenList,
}: WaitPaletteNoTaskProps) {
  return (
    <aside className="wait-palette-no-task">
      <h2>This session has no tq task</h2>
      <p>
        What it waits for is saved on its tq task, so every session of that task
        waits with it. Create or link a task first.
      </p>
      {failure === null ? null : (
        <p className="wait-palette-task-failure" role="alert">
          <span>{failure.title}</span>
          <span>{failure.reason}</span>
        </p>
      )}
      <div className="wait-palette-task-actions">
        <button
          className="wait-palette-task-primary"
          ref={createRef}
          type="button"
          onClick={onCreate}
        >
          {unlinkedTaskNumber === null
            ? 'Create a tq task for it'
            : `Link tq-${String(unlinkedTaskNumber)}`}
        </button>
        <button
          className="wait-palette-task-secondary"
          ref={linkRef}
          type="button"
          onClick={onOpenList}
        >
          Link an existing task…
        </button>
      </div>
      <p className="wait-palette-task-note">
        {unlinkedTaskNumber === null
          ? `The new task is titled ${sessionTitle}${repo === '' ? '' : ` in ${repo}`}. Then you pick what to wait for.`
          : 'Links the task that was already created. Then you pick what to wait for.'}
      </p>
    </aside>
  )
}
