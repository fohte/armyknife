import '#components/quota-panel.css'

import { useId, useState } from 'react'

import type { CliproxyApiAccount } from '#agent-usage'
import { QuotaWindow } from '#components/quota-window'
import { accountFlag } from '#quota-proxy-account'
import { buildProxyPool } from '#quota-proxy-pool'

export function QuotaProxyClaude({
  accounts,
  nowSeconds,
  defaultOpen = false,
}: {
  accounts: CliproxyApiAccount[]
  nowSeconds: number
  defaultOpen?: boolean
}) {
  const [open, setOpen] = useState(defaultOpen)
  const accountsId = useId()
  const pool = buildProxyPool(accounts, nowSeconds)
  return (
    <div className="quota-proxy">
      <button
        aria-controls={accountsId}
        aria-expanded={open}
        className="quota-proxy-toggle"
        onClick={() => {
          setOpen((current) => !current)
        }}
        type="button"
      >
        <span
          className="quota-proxy-name"
          title="Claude Code through CLIProxyAPI"
        >
          claude
        </span>
        <span className="quota-proxy-count">
          {accounts.length} {accounts.length === 1 ? 'account' : 'accounts'}
        </span>
        {pool.issues.count > 0 ? (
          <span
            className="quota-proxy-issues"
            data-issue={pool.issues.worstKind}
            title={pool.issues.text}
          >
            · {pool.issues.count} {pool.issues.count === 1 ? 'issue' : 'issues'}
          </span>
        ) : null}
        <svg
          aria-hidden="true"
          className="quota-proxy-chevron"
          fill="none"
          height="12"
          stroke="currentColor"
          strokeWidth="1.5"
          viewBox="0 0 12 12"
          width="12"
        >
          <path d="M4 2.5 7.5 6 4 9.5" />
        </svg>
      </button>
      {pool.fiveHour === null ? null : (
        <QuotaWindow
          engine="claude"
          label="5h"
          nowSeconds={nowSeconds}
          segments={pool.fiveHour.segments}
          window={pool.fiveHour.window}
        />
      )}
      <QuotaWindow
        engine="claude"
        label="7d"
        nowSeconds={nowSeconds}
        segments={pool.sevenDay.segments}
        window={pool.sevenDay.window}
      />
      {open ? (
        <div className="quota-proxy-accounts" id={accountsId}>
          {pool.accounts.map(({ account, issue, opacity, windows }) => {
            const name = account.label ?? account.id
            return (
              <div className="quota-proxy-account" key={account.id}>
                <div className="quota-proxy-account-head">
                  <span
                    aria-hidden="true"
                    className="quota-proxy-swatch"
                    data-outline={issue?.kind === 'empty' ? 'true' : 'false'}
                    style={{ opacity }}
                  />
                  <span className="quota-proxy-account-name" title={name}>
                    {name}
                  </span>
                  <span
                    className="quota-proxy-flag"
                    data-issue={issue?.kind ?? null}
                  >
                    {accountFlag(account, issue, nowSeconds)}
                  </span>
                </div>
                {issue !== null ? null : (
                  <>
                    {typeof account.quota.fiveHour?.usedPercentage ===
                    'number' ? (
                      <QuotaWindow
                        engine={name}
                        label="5h"
                        nowSeconds={nowSeconds}
                        window={windows.fiveHour}
                      />
                    ) : null}
                    <QuotaWindow
                      engine={name}
                      label="7d"
                      nowSeconds={nowSeconds}
                      window={windows.sevenDay}
                    />
                  </>
                )}
              </div>
            )
          })}
        </div>
      ) : null}
    </div>
  )
}
