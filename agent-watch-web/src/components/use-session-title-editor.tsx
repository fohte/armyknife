import { Button } from '@fohte/ui/button'
import { type SubmitEvent, useContext, useState } from 'react'

import type { ConversationPaneHeaderProps } from '#components/conversation-pane-header-props'
import { ReferencedSessionsContext } from '#referenced-sessions'

export function useSessionTitleEditor({
  session,
  titleEditing = false,
  onAction,
}: Pick<ConversationPaneHeaderProps, 'session' | 'onAction'> & {
  titleEditing?: boolean | undefined
}) {
  const references = useContext(ReferencedSessionsContext)
  const [isEditingTitle, setIsEditingTitle] = useState(titleEditing)
  const [titleDraft, setTitleDraft] = useState(session.title)
  const [isSavingTitle, setIsSavingTitle] = useState(false)

  const saveTitle = async (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault()
    setIsSavingTitle(true)
    const saved = await onAction('title', { title: titleDraft })
    setIsSavingTitle(false)
    if (!saved) return
    // Nothing else updates the title of an unlisted session.
    references?.store.refresh([session.id])
    setIsEditingTitle(false)
  }

  const editTitle = () => {
    setTitleDraft(session.title)
    setIsEditingTitle(true)
  }

  const handleTitleSubmit = (event: SubmitEvent<HTMLFormElement>) => {
    void saveTitle(event)
  }

  const titleEditor = isEditingTitle ? (
    <form className="session-title-editor" onSubmit={handleTitleSubmit}>
      <input
        aria-label="Session title"
        autoFocus
        value={titleDraft}
        disabled={isSavingTitle}
        onChange={(event) => {
          setTitleDraft(event.currentTarget.value)
        }}
      />
      <Button
        className="cursor-pointer"
        type="submit"
        variant="plain"
        disabled={isSavingTitle}
      >
        {isSavingTitle ? 'Saving…' : 'Save'}
      </Button>
      <Button
        className="cursor-pointer"
        type="button"
        variant="plain"
        disabled={isSavingTitle}
        onClick={() => {
          setTitleDraft(session.title)
          setIsEditingTitle(false)
        }}
      >
        Cancel
      </Button>
    </form>
  ) : null

  return { titleEditor, editTitle }
}
