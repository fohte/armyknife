export const sampleCommandOutput = [
  ' RUN  v2.1.4',
  '',
  ' ✓ src/notify/backoff.test.ts (6 tests) 18ms',
  ' ✓ src/notify/send.test.ts (6 tests) 31ms',
  ' ✓ src/notify/queue.test.ts (9 tests) 1.24s',
  ' ✓ src/notify/limit.test.ts (3 tests) 9ms',
  ' ✓ src/notify/schedule.test.ts (12 tests) 4.02s',
  ' ✓ src/notify/format.test.ts (5 tests) 7ms',
  ' ❯ src/notify/retry.test.ts (3/4)',
  '   ✓ stops after the limit 3.01s',
  '   ✓ doubles the wait 6.02s',
  '   ✓ keeps the order 2.10s',
].join('\n')
