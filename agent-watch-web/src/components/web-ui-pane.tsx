import '#components/web-ui-pane.css'

import { Button } from '@fohte/ui/button'

import { webUiTargetUrl } from '#components/web-ui-target-url'

type WebUiPaneProps = {
  name: string
  url: string
  exposedUrl?: string | null
  hostname?: string
  targetUrlOverride?: string | null
  navigationRequestId?: number
  size?: 'desktop' | 'phone'
  previewMessage?: string
  isFullScreen?: boolean
  onToggleFullScreen: () => void
}

export function WebUiPane({
  name,
  url,
  exposedUrl,
  hostname,
  targetUrlOverride,
  navigationRequestId = 0,
  size = 'desktop',
  previewMessage,
  isFullScreen = false,
  onToggleFullScreen,
}: WebUiPaneProps) {
  const isPhone = size === 'phone'
  const targetUrl =
    targetUrlOverride === undefined
      ? webUiTargetUrl(
          { url, exposedUrl: exposedUrl ?? null },
          hostname ?? location.hostname,
        )
      : targetUrlOverride

  const fullScreenLabel = isFullScreen ? 'Exit full screen' : 'Full screen'

  return (
    <section
      className="web-ui-pane"
      data-size={size}
      data-full-screen={isFullScreen ? 'true' : undefined}
      aria-label={name}
    >
      <header className="web-ui-pane-header">
        <span className="web-ui-pane-url">{targetUrl ?? url}</span>
        {targetUrl === null ? null : (
          <a
            className="web-ui-pane-open-new-tab"
            href={targetUrl}
            target="_blank"
            rel="noopener noreferrer"
            aria-label="Open in a new browser tab"
            title="Open in a new browser tab"
          >
            <svg
              width={isPhone ? '20' : '15'}
              height={isPhone ? '20' : '15'}
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M15 3h6v6" />
              <path d="M10 14 21 3" />
              <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
            </svg>
          </a>
        )}
        <Button
          className="web-ui-pane-full-screen"
          type="button"
          variant="plain"
          aria-label={fullScreenLabel}
          title={fullScreenLabel}
          onClick={onToggleFullScreen}
        >
          <svg
            width={isPhone ? '20' : '15'}
            height={isPhone ? '20' : '15'}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            {isFullScreen ? (
              <>
                <path d="M8 3v3a2 2 0 0 1-2 2H3" />
                <path d="M21 8h-3a2 2 0 0 1-2-2V3" />
                <path d="M3 16h3a2 2 0 0 1 2 2v3" />
                <path d="M16 21v-3a2 2 0 0 1 2-2h3" />
              </>
            ) : (
              <>
                <path d="M8 3H5a2 2 0 0 0-2 2v3" />
                <path d="M21 8V5a2 2 0 0 0-2-2h-3" />
                <path d="M3 16v3a2 2 0 0 0 2 2h3" />
                <path d="M16 21h3a2 2 0 0 0 2-2v-3" />
              </>
            )}
          </svg>
        </Button>
      </header>
      {previewMessage !== undefined ? (
        <div className="web-ui-pane-preview">{previewMessage}</div>
      ) : targetUrl !== null ? (
        <iframe
          key={navigationRequestId}
          title={`${name} web interface`}
          src={targetUrl}
        />
      ) : (
        <p className="web-ui-pane-unavailable" role="status">
          This interface is unavailable outside this machine. Local URL: {url}
        </p>
      )}
    </section>
  )
}
