import { createContext } from 'react'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import type { WebUiLinkTarget } from '#components/markdown-session-links'

export type MarkdownComponentContextValue = {
  sessionIds: ReadonlySet<string>
  onSelectSession?: (id: string) => void
  onSelectMessage?: (sessionId: string, messageId: string) => void
  webUis: readonly WebUiLinkTarget[]
  imageSources?: Readonly<Record<string, string | null>>
  unmappedImagePathsAreLocal?: boolean
  onOpenWebUi?: (webUi: WebUiLinkTarget, url: string) => void
  mobile?: boolean
  commandContext?: {
    messageText: string
    sessionId: string
    sessionTitle: string
    onCommandExecuted?: CommandOutputRefresh
    onCommandStarted?: CommandOutputStart
  }
}

export const MarkdownComponentContext =
  createContext<MarkdownComponentContextValue>({
    sessionIds: new Set(),
    webUis: [],
  })
