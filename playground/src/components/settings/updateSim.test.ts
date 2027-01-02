import { describe, expect, it } from 'vitest'
import { APP_META, LATEST_RELEASE } from './settingsData'
import {
  CHECK_ERROR_MESSAGE,
  advanceUpdateDownload,
  beginUpdateCheck,
  beginUpdateDownload,
  beginUpdateInstall,
  cancelUpdateDownload,
  compareVersions,
  createUpdateState,
  failUpdateCheck,
  finishUpdateCheck,
  finishUpdateInstall,
  finishUpdateVerify,
} from './updateSim'

function runToReady(state = createUpdateState()) {
  let next = beginUpdateCheck(state)
  next = finishUpdateCheck(next)
  next = beginUpdateDownload(next)
  next = advanceUpdateDownload(next, 100)
  return finishUpdateVerify(next)
}

function runToDone(state = createUpdateState()) {
  return finishUpdateInstall(beginUpdateInstall(runToReady(state)))
}

describe('settings update simulation state machine', () => {
  it('starts at the real project version and finds a newer release', () => {
    const state = createUpdateState()
    expect(state).toEqual({
      phase: 'idle',
      progress: 0,
      version: null,
      currentVersion: APP_META.version,
      error: null,
    })
    expect(APP_META.version).toBe('0.1.4')
    expect(LATEST_RELEASE.version).toBe('0.1.5')

    const checking = beginUpdateCheck(state)
    expect(checking.phase).toBe('checking')
    const available = finishUpdateCheck(checking)
    expect(available).toEqual({
      phase: 'available',
      progress: 0,
      version: LATEST_RELEASE.version,
      currentVersion: APP_META.version,
      error: null,
    })
  })

  it('runs download, cancel, verify, install and updates the simulated current version', () => {
    let state = finishUpdateCheck(beginUpdateCheck(createUpdateState()))
    state = beginUpdateDownload(state)
    expect(state.phase).toBe('downloading')
    expect(state.progress).toBe(0)

    state = advanceUpdateDownload(state, 25)
    expect(state.phase).toBe('downloading')
    expect(state.progress).toBe(25)

    const cancelled = cancelUpdateDownload(state)
    expect(cancelled).toEqual({
      phase: 'available',
      progress: 0,
      version: LATEST_RELEASE.version,
      currentVersion: APP_META.version,
      error: null,
    })

    state = advanceUpdateDownload(beginUpdateDownload(cancelled), 100)
    expect(state.phase).toBe('verifying')
    expect(state.progress).toBe(100)

    state = finishUpdateVerify(state)
    expect(state.phase).toBe('ready')

    state = beginUpdateInstall(state)
    expect(state.phase).toBe('installing')

    state = finishUpdateInstall(state)
    expect(state).toEqual({
      phase: 'done',
      progress: 100,
      version: LATEST_RELEASE.version,
      currentVersion: LATEST_RELEASE.version,
      error: null,
    })
  })

  it('reports up to date when checking again after the simulated update', () => {
    const done = runToDone()
    expect(done.currentVersion).toBe('0.1.5')
    const upToDate = finishUpdateCheck(beginUpdateCheck(done))
    expect(upToDate).toEqual({
      phase: 'upToDate',
      progress: 0,
      version: null,
      currentVersion: '0.1.5',
      error: null,
    })
    const checkedAgain = finishUpdateCheck(beginUpdateCheck(upToDate))
    expect(checkedAgain.phase).toBe('upToDate')
    expect(checkedAgain.currentVersion).toBe('0.1.5')
  })

  it('treats newer or equal simulated versions as up to date', () => {
    const equal = finishUpdateCheck(beginUpdateCheck(createUpdateState('0.1.5')))
    expect(equal.phase).toBe('upToDate')
    const newer = finishUpdateCheck(beginUpdateCheck(createUpdateState('0.2.0')))
    expect(newer.phase).toBe('upToDate')
    expect(newer.currentVersion).toBe('0.2.0')
  })

  it('simulates a check failure and allows retrying from the error state', () => {
    const checking = beginUpdateCheck(createUpdateState())
    const failed = failUpdateCheck(checking)
    expect(failed).toEqual({
      phase: 'error',
      progress: 0,
      version: null,
      currentVersion: APP_META.version,
      error: CHECK_ERROR_MESSAGE,
    })
    const custom = failUpdateCheck(checking, '自定义失败')
    expect(custom.error).toBe('自定义失败')

    const retry = beginUpdateCheck(failed)
    expect(retry.phase).toBe('checking')
    expect(retry.error).toBeNull()
    expect(finishUpdateCheck(retry).phase).toBe('available')
  })

  it('ignores actions that do not match the current phase', () => {
    const idle = createUpdateState()
    expect(beginUpdateDownload(idle)).toBe(idle)
    expect(beginUpdateInstall(idle)).toBe(idle)
    expect(finishUpdateCheck(idle)).toBe(idle)
    expect(finishUpdateInstall(idle)).toBe(idle)
    expect(cancelUpdateDownload(idle)).toBe(idle)
    expect(failUpdateCheck(idle)).toBe(idle)

    const checking = beginUpdateCheck(idle)
    expect(beginUpdateCheck(checking)).toBe(checking)
    expect(beginUpdateDownload(checking)).toBe(checking)
    expect(cancelUpdateDownload(checking)).toBe(checking)

    const available = finishUpdateCheck(checking)
    expect(beginUpdateCheck(available)).toBe(available)
    expect(finishUpdateVerify(available)).toBe(available)

    const ready = runToReady()
    expect(beginUpdateCheck(ready)).toBe(ready)
    expect(beginUpdateInstall(ready).phase).toBe('installing')
  })

  it('guards against invalid progress steps', () => {
    const downloading = beginUpdateDownload(finishUpdateCheck(beginUpdateCheck(createUpdateState())))
    expect(advanceUpdateDownload(downloading, -10)).toEqual(downloading)
    expect(advanceUpdateDownload(downloading, Number.NaN)).toEqual(downloading)
    const nearEnd = advanceUpdateDownload(downloading, 90)
    const finished = advanceUpdateDownload(nearEnd, 999)
    expect(finished.phase).toBe('verifying')
    expect(finished.progress).toBe(100)
  })

  it('compares dot-separated version numbers numerically', () => {
    expect(compareVersions('0.1.4', '0.1.5')).toBe(-1)
    expect(compareVersions('0.1.5', '0.1.5')).toBe(0)
    expect(compareVersions('0.2.0', '0.1.9')).toBe(1)
    expect(compareVersions('1.0', '1.0.0')).toBe(0)
    expect(compareVersions('bad', '0.0.0')).toBe(0)
  })
})
