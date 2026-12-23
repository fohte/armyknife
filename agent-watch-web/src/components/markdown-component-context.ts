import { createContext } from 'react'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import type { WebUiLinkTarget } from '#components/markdown-session-links'

export type MarkdownComponentContextValue = {
  onSelectMessage?: (sessionId: string, messageId: string) => void
  webUis: readonly WebUiLinkTarget[]
  imageSources?: Readonly<Record<string, string | null>>
  unmappedImagePathsAreLocal?: boolean
  onOpenWebUi?: (webUi: WebUiLinkTarget, url: string) => void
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
    webUis: [],
  })

// Set in the label of a link, where nothing else can be pressed.
export const InLinkContext = createContext(false)
