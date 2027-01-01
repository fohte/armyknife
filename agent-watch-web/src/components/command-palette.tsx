import '#components/command-palette.css'

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'

import {
  buildCommandPaletteGroups,
  buildPickedSessionGroups,
  type PaletteItem,
  type PaletteScope,
  paletteSearchHits,
  type PickedPaletteItem,
  splitScopePrefix,
} from '#command-palette-model'
import {
  getCommandPaletteModifierLabel,
  getCommandPaletteShortcut,
} from '#command-palette-shortcut'
import { CommandPaletteActionsMenu } from '#components/command-palette-actions-menu'
import { CommandPaletteActionsSheet } from '#components/command-palette-actions-sheet'
import { CommandPaletteChip } from '#components/command-palette-chip'
import { CommandPaletteHints } from '#components/command-palette-hints'
import { CommandPaletteResults } from '#components/command-palette-results'
import { isImeKey } from '#components/compose-keys'
import { RestartSessionConfirmation } from '#components/restart-session-confirmation'
import {
  type CommandPaletteActionHandlers,
  useCommandPaletteActionMenu,
} from '#components/use-command-palette-action-menu'
import type { Session } from '#types'

type CommandPaletteProps = CommandPaletteActionHandlers & {
  sessions: readonly Session[]
  recentSessionIds: readonly string[]
  initialQuery?: string
  initialScope?: PaletteScope
  initialActionItemId?: string
  initialSheetItemId?: string
  initialPickedItemId?: string
  openSessionId?: string | undefined
  mobile?: boolean
  pendingFocusSessionId?: string | null
}

// A task or project whose sessions the palette is listing. `back` is the list it
// was picked from.
type Picked = {
  item: PickedPaletteItem
  back: { query: string; scope: PaletteScope }
}

const SCOPES: Array<{ key: PaletteScope; label: string }> = [
  { key: 'all', label: 'All' },
  { key: 'sessions', label: 'Sessions' },
  { key: 'tasks', label: 'tq tasks #' },
  { key: 'projects', label: 'Projects @' },
  { key: 'commands', label: 'Commands >' },
]

export function CommandPalette({
  sessions,
  recentSessionIds,
  initialQuery = '',
  initialScope = 'all',
  initialActionItemId,
  initialSheetItemId,
  initialPickedItemId,
  openSessionId,
  mobile = false,
  pendingFocusSessionId = null,
  onClose,
  onCloseSession,
  onRestartSession,
  onOpenSession,
  onOpenSessionBeside,
  onLater,
  onOpenInTerminal,
  onRunCommand,
}: CommandPaletteProps) {
  const [picked, setPicked] = useState<Picked | null>(() => {
    const item = [
      ...buildCommandPaletteGroups(sessions, '', 'tasks', []).groups,
      ...buildCommandPaletteGroups(sessions, '', 'projects', []).groups,
    ]
      .flatMap((group) => group.items)
      .find((item) => item.id === initialPickedItemId)
    return item?.type === 'task' || item?.type === 'project'
      ? { item, back: { query: initialQuery, scope: initialScope } }
      : null
  })
  const [query, setQuery] = useState(picked === null ? initialQuery : '')
  const [scope, setScope] = useState<PaletteScope>(
    picked === null ? initialScope : 'sessions',
  )
  const [activeIndex, setActiveIndex] = useState(0)
  const [restartConfirmationSession, setRestartConfirmationSession] =
    useState<Session | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const results = useMemo(
    () =>
      picked === null
        ? buildCommandPaletteGroups(
            sessions,
            query,
            scope,
            recentSessionIds,
            openSessionId,
          )
        : buildPickedSessionGroups(
            sessions,
            picked.item,
            query,
            recentSessionIds,
          ),
    [openSessionId, picked, query, recentSessionIds, scope, sessions],
  )
  const hits = useMemo(() => paletteSearchHits(results), [results])
  const { groups, missing } = results
  const items = groups.flatMap((group) => group.items)
  const shortcut = getCommandPaletteShortcut(navigator.platform)
  const modifierLabel = getCommandPaletteModifierLabel(shortcut)
  const menu = useCommandPaletteActionMenu({
    initialItem:
      items.find(
        (item) => item.id === (initialSheetItemId ?? initialActionItemId),
      ) ?? null,
    initialSheet: initialSheetItemId !== undefined,
    onShowSessions: activate,
    onConfirmRestart: setRestartConfirmationSession,
    handlers: {
      onClose,
      onCloseSession,
      onRestartSession,
      onOpenSession,
      onOpenSessionBeside,
      onLater,
      onOpenInTerminal,
      onRunCommand: runCommand,
    },
  })
  const inputLabel =
    picked === null
      ? 'Jump to a session, tq task or project, or type > for commands'
      : 'Search its sessions'

  useEffect(() => {
    if (restartConfirmationSession !== null) return
    if (menu.item === null) {
      inputRef.current?.focus()
      return
    }
    document
      .querySelector<HTMLButtonElement>(
        '[data-palette-action-active="true"] button',
      )
      ?.focus()
  }, [menu.item, menu.activeIndex, restartConfirmationSession])

  useEffect(() => {
    setActiveIndex((index) => Math.min(index, Math.max(0, items.length - 1)))
  }, [items.length])

  // A live update can move a command that runs without asking to the selected
  // position, so the selection stays on its row, or moves off the commands when
  // the row is gone and another kind of row is listed. Before paint, ahead of
  // Enter.
  const listed = useRef({ sessions, groups })
  useLayoutEffect(() => {
    const before = listed.current
    listed.current = { sessions, groups }
    if (before.sessions === sessions) return
    const id = before.groups.flatMap((group) => group.items)[activeIndex]?.id
    if (id === undefined) return
    const next = groups.flatMap((group) => group.items)
    let index = next.findIndex((item) => item.id === id)
    const samePosition = next[Math.min(activeIndex, next.length - 1)]
    if (index < 0 && samePosition?.type === 'command') {
      index = next.findIndex((item) => item.type !== 'command')
    }
    if (index >= 0) setActiveIndex(index)
  }, [sessions, groups, activeIndex])

  // The list stays behind the actions menu, so its selection follows the menu's
  // row when a live update reorders the list.
  useEffect(() => {
    // The sheet only highlights its row, so that the hints stay as they were.
    if (menu.sheet) return
    const index = groups
      .flatMap((group) => group.items)
      .findIndex((item) => item.id === menu.item?.id)
    if (index >= 0) setActiveIndex(index)
  }, [groups, menu.item, menu.sheet])

  // The first row is reached by scrolling to the top, as scrolling only to the
  // row would hide the heading and the missing words above it.
  useEffect(() => {
    if (activeIndex === 0) {
      if (listRef.current !== null) listRef.current.scrollTop = 0
      return
    }
    document
      .querySelector<HTMLElement>('[data-palette-active="true"]')
      ?.scrollIntoView({ block: 'nearest' })
  }, [activeIndex, picked, query, scope])

  function runCommand(command: Extract<PaletteItem, { type: 'command' }>) {
    if (command.closeSessionId !== undefined) {
      onCloseSession(command.closeSessionId)
      return
    }
    onRunCommand(command)
  }

  function activate(item: PaletteItem | undefined) {
    if (item === undefined) return
    if (item.type === 'session') {
      onOpenSession(item.session.id)
      return
    }
    if (item.type === 'command') {
      runCommand(item)
      return
    }
    setPicked({ item, back: { query, scope } })
    setQuery('')
    setScope('sessions')
    setActiveIndex(0)
    // A clicked row unmounts and would take the focus with it.
    inputRef.current?.focus()
  }

  function unpick() {
    if (picked === null) return
    const { query, scope } = picked.back
    // The list may have changed meanwhile, so the row is found by its ID.
    const index = buildCommandPaletteGroups(
      sessions,
      query,
      scope,
      recentSessionIds,
      openSessionId,
    )
      .groups.flatMap((group) => group.items)
      .findIndex((item) => item.id === picked.item.id)
    menu.close()
    setPicked(null)
    setQuery(query)
    setScope(scope)
    setActiveIndex(Math.max(0, index))
    inputRef.current?.focus()
  }

  function selectScope(nextScope: PaletteScope) {
    if (picked !== null && nextScope === 'sessions') return
    menu.close()
    setPicked(null)
    setScope(nextScope)
    setQuery((current) => splitScopePrefix(current).rest)
    setActiveIndex(0)
  }

  return (
    <div
      className="command-palette-overlay"
      onMouseDown={(event) => {
        if (
          event.target instanceof Element &&
          event.target.closest('.restart-session-confirmation') !== null
        ) {
          return
        }
        onClose()
      }}
    >
      {restartConfirmationSession === null ? null : (
        <RestartSessionConfirmation
          mobile={mobile}
          session={restartConfirmationSession}
          onCancel={() => {
            setRestartConfirmationSession(null)
          }}
          onConfirm={() => {
            onRestartSession({
              type: 'restart',
              sessionId: restartConfirmationSession.id,
            })
            setRestartConfirmationSession(null)
            onClose()
          }}
        />
      )}
      <section
        aria-label="Jump to"
        aria-modal="true"
        className="command-palette"
        role="dialog"
        onMouseDown={(event) => {
          event.stopPropagation()
        }}
        onKeyDown={(event) => {
          if (isImeKey(event)) return
          const modKey = event[shortcut.modifier]
          if (menu.handleKey(event.key, event.ctrlKey, modKey)) {
            event.preventDefault()
            return
          }
          if (event.key === 'Escape') {
            event.preventDefault()
            onClose()
          } else if (
            event.key === 'Backspace' &&
            picked !== null &&
            menu.item === null &&
            query === ''
          ) {
            event.preventDefault()
            unpick()
          } else if (
            event.key === 'ArrowDown' ||
            (event.ctrlKey && event.key === 'n')
          ) {
            event.preventDefault()
            setActiveIndex((index) => Math.min(items.length - 1, index + 1))
          } else if (
            event.key === 'ArrowUp' ||
            (event.ctrlKey && event.key === 'p')
          ) {
            event.preventDefault()
            setActiveIndex((index) => Math.max(0, index - 1))
          } else if (event.key === 'Enter') {
            event.preventDefault()
            const item = items[activeIndex]
            if (!(modKey && menu.runModEnter(item ?? null))) activate(item)
          } else if (event.key === 'ArrowRight') {
            const input = inputRef.current
            if (
              event.target === input &&
              (input.selectionStart !== input.value.length ||
                input.selectionStart !== input.selectionEnd)
            ) {
              return
            }
            event.preventDefault()
            const item = items[activeIndex]
            if (item !== undefined) menu.open(item)
          } else if (event.key === 'Tab') {
            event.preventDefault()
            if (picked !== null) return
            const currentIndex = SCOPES.findIndex((item) => item.key === scope)
            const offset = event.shiftKey ? -1 : 1
            const nextIndex =
              (currentIndex + offset + SCOPES.length) % SCOPES.length
            selectScope(SCOPES[nextIndex]?.key ?? 'all')
          }
        }}
      >
        <div className="command-palette-search">
          <span className="command-palette-search-icon" aria-hidden="true">
            ⌕
          </span>
          {picked === null ? null : (
            <CommandPaletteChip
              item={picked.item}
              mobile={mobile}
              onRemove={unpick}
            />
          )}
          <input
            ref={inputRef}
            aria-label={inputLabel}
            autoComplete="off"
            onChange={(event) => {
              const nextQuery = event.currentTarget.value
              setQuery(nextQuery)
              setActiveIndex(0)
              if (picked !== null) return
              const prefixScope = splitScopePrefix(nextQuery).scope
              if (prefixScope !== undefined) setScope(prefixScope)
            }}
            onMouseDown={menu.close}
            placeholder={inputLabel}
            value={query}
          />
          <button
            className="command-palette-escape"
            onClick={onClose}
            type="button"
          >
            esc
          </button>
        </div>
        <div
          aria-label="Jump scope"
          className="command-palette-scopes"
          role="tablist"
        >
          {SCOPES.map((item) => (
            <button
              key={item.key}
              aria-selected={scope === item.key}
              className={scope === item.key ? 'is-active' : ''}
              onClick={() => {
                selectScope(item.key)
              }}
              role="tab"
              type="button"
            >
              {item.label}
            </button>
          ))}
        </div>
        <div
          aria-label="Jump results"
          className="command-palette-results"
          ref={listRef}
          role="listbox"
        >
          <CommandPaletteResults
            groups={groups}
            missing={missing}
            hits={hits}
            activeIndex={
              menu.sheet
                ? items.findIndex((item) => item.id === menu.item?.id)
                : activeIndex
            }
            onHover={(index) => {
              if (menu.item === null) setActiveIndex(index)
            }}
            onSelect={(item) => {
              if (menu.item === null) activate(item)
              else menu.close()
            }}
            onLongPress={
              mobile
                ? (item) => {
                    menu.open(item, true)
                  }
                : undefined
            }
          />
        </div>
        <CommandPaletteHints
          actionsOpen={menu.item !== null && !menu.sheet}
          selectedType={items[activeIndex]?.type}
          picked={picked !== null}
          modifierLabel={modifierLabel}
        />
        {menu.item === null || menu.sheet ? null : (
          <CommandPaletteActionsMenu
            item={menu.item}
            actions={menu.actions}
            activeIndex={menu.activeIndex}
            modifierLabel={modifierLabel}
            pendingFocusSessionId={pendingFocusSessionId}
            copyStatus={menu.copyStatus}
            onHover={menu.hover}
            onSelect={menu.run}
          />
        )}
      </section>
      {/* Outside the dialog, so that its keys do not move the list. */}
      {menu.item === null || !menu.sheet ? null : (
        <CommandPaletteActionsSheet
          item={menu.item}
          actions={menu.actions}
          pendingFocusSessionId={pendingFocusSessionId}
          copyStatus={menu.copyStatus}
          onSelect={menu.run}
          onCancel={menu.close}
        />
      )}
    </div>
  )
}
