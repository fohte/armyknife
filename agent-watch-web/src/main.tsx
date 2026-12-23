import '#index.css'

import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import { App } from '#App'
import { applyDesktopTitleBarMarker } from '#desktop-titlebar'
import { ReferencedFilesProvider } from '#referenced-files-provider'

applyDesktopTitleBarMarker(navigator.userAgent, document.documentElement)

const rootElement = document.getElementById('root')

if (rootElement) {
  createRoot(rootElement).render(
    <StrictMode>
      <ReferencedFilesProvider>
        <App />
      </ReferencedFilesProvider>
    </StrictMode>,
  )
}
