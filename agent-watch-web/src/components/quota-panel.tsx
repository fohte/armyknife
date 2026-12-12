import '#components/quota-panel.css'

import type { CliproxyApiUsage, EngineQuota } from '#agent-usage'
import { QuotaProxyClaude } from '#components/quota-proxy-claude'
import { QuotaWindow } from '#components/quota-window'

type Quotas = {
  claude: EngineQuota | null
  codex: EngineQuota | null
}

type QuotaPanelProps = {
  quotas: Quotas | null
  cliProxyApi?: CliproxyApiUsage | null
  proxyDefaultOpen?: boolean
  error?: boolean
  isMobile?: boolean
  nowSeconds?: number
}

export function QuotaPanel({
  quotas,
  cliProxyApi = null,
  proxyDefaultOpen = false,
  error = false,
  isMobile = false,
  nowSeconds = Math.floor(Date.now() / 1_000),
}: QuotaPanelProps) {
  // With proxy accounts, the claude row is their pool instead of the direct connection.
  const proxyAccounts =
    cliProxyApi !== null && cliProxyApi.accounts.length > 0
      ? cliProxyApi.accounts
      : null
  const engines = [
    { id: 'claude', title: 'Claude Code', quota: quotas?.claude ?? null },
    { id: 'codex', title: 'Codex', quota: quotas?.codex ?? null },
  ] as const
  return (
    <section
      aria-label="Quota"
      className="quota-panel"
      data-mobile={isMobile ? 'true' : 'false'}
    >
      {engines.map(({ id, title, quota }) =>
        id === 'claude' && proxyAccounts !== null ? (
          <QuotaProxyClaude
            accounts={proxyAccounts}
            defaultOpen={proxyDefaultOpen}
            key={id}
            nowSeconds={nowSeconds}
          />
        ) : (
          <div className="quota-engine" key={id}>
            <span className="quota-engine-name" title={title}>
              {id}
            </span>
            <QuotaWindow
              engine={id}
              label="5h"
              nowSeconds={nowSeconds}
              window={quota?.rateLimits.fiveHour ?? null}
            />
            <QuotaWindow
              engine={id}
              label="7d"
              nowSeconds={nowSeconds}
              window={quota?.rateLimits.sevenDay ?? null}
            />
          </div>
        ),
      )}
      {cliProxyApi !== null && cliProxyApi.error !== null ? (
        <span className="quota-panel-error" role="status">
          CLIProxyAPI refresh failed: {cliProxyApi.error}
        </span>
      ) : null}
      {error ? (
        <span className="quota-panel-error" role="status">
          {quotas === null
            ? 'Usage unavailable'
            : 'Refresh failed; showing stale usage'}
        </span>
      ) : null}
    </section>
  )
}
