import { describe, expect, it } from 'vitest'

import { createConnectionController } from './connection.js'

describe('createConnectionController', () => {
  it('retries the failed session URL after the server responds', () => {
    const actions: string[] = []
    const controllerActions = {
      showWaitingPage: () => actions.push('show-waiting'),
      replaceWaitingPage: (url: string) => actions.push(`replace:${url}`),
      startProbing: () => actions.push('start-probing'),
      stopProbing: () => actions.push('stop-probing'),
    }
    const controller = createConnectionController(
      'http://127.0.0.1:4317',
      'http://127.0.0.1:4317/',
      controllerActions,
    )

    controller.mainFrameDidFail(
      'http://127.0.0.1:4317/?session=session-example',
    )
    controller.probe(false)
    controller.probe(true)

    expect(actions).toEqual([
      'show-waiting',
      'start-probing',
      'stop-probing',
      'replace:http://127.0.0.1:4317/?session=session-example',
    ])
  })

  it('stops probing after the main frame loads', () => {
    const actions: string[] = []
    const controller = createConnectionController(
      'http://127.0.0.1:4317',
      'http://127.0.0.1:4317/',
      {
        showWaitingPage: () => actions.push('show-waiting'),
        replaceWaitingPage: (url: string) => actions.push(`replace:${url}`),
        startProbing: () => actions.push('start-probing'),
        stopProbing: () => actions.push('stop-probing'),
      },
    )

    controller.mainFrameDidFail('http://127.0.0.1:4317/')
    controller.mainFrameDidLoad('http://127.0.0.1:4317/')

    expect(actions).toEqual(['show-waiting', 'start-probing', 'stop-probing'])
  })

  it.each([
    {
      name: 'keeps a loaded page when its server probe fails',
      failedUrl: undefined,
      loadedUrl: 'http://127.0.0.1:4317/?session=session-example',
      serverResponded: false,
      expected: ['stop-probing'],
    },
    {
      name: 'uses the configured URL when a failed URL is external',
      failedUrl: 'https://example.test/',
      loadedUrl: undefined,
      serverResponded: true,
      expected: [
        'show-waiting',
        'start-probing',
        'stop-probing',
        'replace:http://127.0.0.1:4317/',
      ],
    },
  ])('$name', ({ failedUrl, loadedUrl, serverResponded, expected }) => {
    const actions: string[] = []
    const controllerActions = {
      showWaitingPage: () => actions.push('show-waiting'),
      replaceWaitingPage: (url: string) => actions.push(`replace:${url}`),
      startProbing: () => actions.push('start-probing'),
      stopProbing: () => actions.push('stop-probing'),
    }
    const controller = createConnectionController(
      'http://127.0.0.1:4317',
      'http://127.0.0.1:4317/',
      controllerActions,
    )

    if (loadedUrl !== undefined) controller.mainFrameDidLoad(loadedUrl)
    if (failedUrl !== undefined) controller.mainFrameDidFail(failedUrl)
    controller.probe(serverResponded)

    expect(actions).toEqual(expected)
  })
})
