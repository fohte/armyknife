type RefreshWaiter = {
  sessionId: string
  resolve: () => void
  claimed: boolean
}

export class ConversationPaneRefreshWaiters {
  private waiters: RefreshWaiter[] = []

  waitForNextRefresh(sessionId: string) {
    return new Promise<void>((resolve) => {
      this.waiters.push({ sessionId, resolve, claimed: false })
    })
  }

  claimForRefresh(sessionId: string) {
    const waiters = this.waiters.filter(
      (waiter) => waiter.sessionId === sessionId && !waiter.claimed,
    )
    for (const waiter of waiters) waiter.claimed = true
    return waiters
  }

  resolve(waiters: readonly RefreshWaiter[]) {
    const completedWaiters = new Set(waiters)
    this.waiters = this.waiters.filter(
      (waiter) => !completedWaiters.has(waiter),
    )
    for (const waiter of waiters) waiter.resolve()
  }

  cancelSession(sessionId: string) {
    const cancelledWaiters = this.waiters.filter(
      (waiter) => waiter.sessionId === sessionId,
    )
    this.waiters = this.waiters.filter(
      (waiter) => waiter.sessionId !== sessionId,
    )
    for (const waiter of cancelledWaiters) waiter.resolve()
  }
}
