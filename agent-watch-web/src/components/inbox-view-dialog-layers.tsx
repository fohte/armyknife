import { InboxFilterDialog } from '#components/inbox-filter-dialog'
import { SessionRowActionsSheet } from '#components/session-row-actions-sheet'
import type { SavedInboxViewSummary } from '#saved-inbox-views'
import type { Session } from '#types'

type InboxViewDialogLayersProps = {
  sessions: readonly Session[]
  savedViews: readonly SavedInboxViewSummary[]
  onSelectSavedView: (id: string) => void
  onDeleteSavedView?: ((id: string) => boolean) | undefined
  mobile: boolean
  filterDialogOpen: boolean
  draftQuery: string
  onDraftQueryChange: (query: string) => void
  onApplyFilter: () => void
  onCloseFilter: () => void
  actionSheetSession: Session | null
  // Whether the sheet was opened from an item row.
  actionSheetForItem?: boolean | undefined
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onDismissActions: () => void
}

export function InboxViewDialogLayers({
  sessions,
  savedViews,
  onSelectSavedView,
  onDeleteSavedView,
  mobile,
  filterDialogOpen,
  draftQuery,
  onDraftQueryChange,
  onApplyFilter,
  onCloseFilter,
  actionSheetSession,
  actionSheetForItem = false,
  onLater,
  onCloseSession,
  onDismissActions,
}: InboxViewDialogLayersProps) {
  return (
    <>
      {filterDialogOpen ? (
        <InboxFilterDialog
          sessions={sessions}
          savedViews={savedViews}
          onSelectSavedView={onSelectSavedView}
          onDeleteSavedView={onDeleteSavedView}
          mobile={mobile}
          query={draftQuery}
          onQueryChange={onDraftQueryChange}
          onApply={onApplyFilter}
          onClose={onCloseFilter}
        />
      ) : null}
      {actionSheetSession === null ? null : (
        <SessionRowActionsSheet
          session={actionSheetSession}
          onLater={() => {
            onDismissActions()
            onLater?.(actionSheetSession.id)
          }}
          onCloseSession={
            (actionSheetSession.category === 'done' && !actionSheetForItem) ||
            onCloseSession === undefined
              ? undefined
              : () => {
                  onDismissActions()
                  onCloseSession(actionSheetSession.id)
                }
          }
          onCancel={onDismissActions}
        />
      )}
    </>
  )
}
