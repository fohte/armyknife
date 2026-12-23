export const retrySource = `import { sleep } from '../lib/sleep'
import { recordFailure } from './record'

const FIRST_WAIT_MS = 2000

export type Send = () => Promise<Response>

// The limit comes from the configuration.

export async function retry(send: Send, limit: number) {
  for (let i = 1; ; i++) {
    try { return await send() }
    catch (e) { if (i >= limit) throw e }
    await sleep(FIRST_WAIT_MS * 2 ** (i - 1))
  }
}

export async function retryAll(items: Item[], limit: number) {
  const failed: Item[] = []
  for (const item of items) {
    try {
      await retry(() => item.send(), limit)
    } catch (e) {
      failed.push(item)
      await recordFailure(item, e)
    }
  }
  return failed
}

// Used to give each target a limit of its own.
export function limitFor(target: Target, config: Config) {
  return config.limits[target.id] ?? config.limit
}

export function isRetryable(res: Response) {
  return res.status >= 500 || res.status === 429
}
`

export const retryDocument = `# Sending notifications again

A notification that fails to send is sent again after a wait.

## Limit

The limit is three attempts. A notification that fails all three is recorded with the reason.

## Waits

- 2 seconds before the first retry
- 4 seconds before the second
- 8 seconds before the third
`
