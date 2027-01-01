import { APP_META, LATEST_RELEASE } from './settingsData'

export type UpdatePhase =
  | 'idle'
  | 'checking'
  | 'available'
  | 'downloading'
  | 'verifying'
  | 'ready'
  | 'installing'
  | 'done'
  | 'upToDate'
  | 'error'

export interface UpdateState {
  phase: UpdatePhase
  progress: number
  version: string | null
  currentVersion: string
  error: string | null
}

export const CHECK_DELAY_MS = 550
export const DOWNLOAD_TICK_MS = 120
export const DOWNLOAD_STEP = 12.5
export const VERIFY_DELAY_MS = 450
export const INSTALL_DELAY_MS = 600
export const CHECK_ERROR_MESSAGE = '无法连接更新服务，请检查网络后重试。'

export function compareVersions(left: string, right: string): number {
  const a = left.split('.').map((part) => Number.parseInt(part, 10) || 0)
  const b = right.split('.').map((part) => Number.parseInt(part, 10) || 0)
  const length = Math.max(a.length, b.length)
  for (let index = 0; index < length; index += 1) {
    const x = a[index] ?? 0
    const y = b[index] ?? 0
    if (x !== y) return x < y ? -1 : 1
  }
  return 0
}

export function createUpdateState(currentVersion: string = APP_META.version): UpdateState {
  return {
    phase: 'idle',
    progress: 0,
    version: null,
    currentVersion,
    error: null,
  }
}

export function beginUpdateCheck(state: UpdateState): UpdateState {
  const allowed: UpdatePhase[] = ['idle', 'done', 'upToDate', 'error']
  if (!allowed.includes(state.phase)) return state
  return { ...state, phase: 'checking', progress: 0, version: null, error: null }
}

export function finishUpdateCheck(state: UpdateState): UpdateState {
  if (state.phase !== 'checking') return state
  if (compareVersions(state.currentVersion, LATEST_RELEASE.version) >= 0) {
    return { ...state, phase: 'upToDate', progress: 0, version: null, error: null }
  }
  return {
    ...state,
    phase: 'available',
    progress: 0,
    version: LATEST_RELEASE.version,
    error: null,
  }
}

export function failUpdateCheck(
  state: UpdateState,
  message: string = CHECK_ERROR_MESSAGE,
): UpdateState {
  if (state.phase !== 'checking') return state
  return { ...state, phase: 'error', progress: 0, version: null, error: message }
}

export function beginUpdateDownload(state: UpdateState): UpdateState {
  if (state.phase !== 'available') return state
  return {
    ...state,
    phase: 'downloading',
    progress: 0,
    version: state.version ?? LATEST_RELEASE.version,
    error: null,
  }
}

export function advanceUpdateDownload(state: UpdateState, step = DOWNLOAD_STEP): UpdateState {
  if (state.phase !== 'downloading') return state
  const delta = Number.isFinite(step) && step > 0 ? step : 0
  const next = Math.min(100, state.progress + delta)
  if (next >= 100) {
    return {
      ...state,
      phase: 'verifying',
      progress: 100,
      version: state.version ?? LATEST_RELEASE.version,
      error: null,
    }
  }
  return { ...state, progress: next }
}

export function cancelUpdateDownload(state: UpdateState): UpdateState {
  if (state.phase !== 'downloading') return state
  return {
    ...state,
    phase: 'available',
    progress: 0,
    version: state.version ?? LATEST_RELEASE.version,
    error: null,
  }
}

export function finishUpdateVerify(state: UpdateState): UpdateState {
  if (state.phase !== 'verifying') return state
  return {
    ...state,
    phase: 'ready',
    progress: 100,
    version: state.version ?? LATEST_RELEASE.version,
    error: null,
  }
}

export function beginUpdateInstall(state: UpdateState): UpdateState {
  if (state.phase !== 'ready') return state
  return {
    ...state,
    phase: 'installing',
    progress: 100,
    version: state.version ?? LATEST_RELEASE.version,
    error: null,
  }
}

export function finishUpdateInstall(state: UpdateState): UpdateState {
  if (state.phase !== 'installing') return state
  const installed = state.version ?? LATEST_RELEASE.version
  return {
    ...state,
    phase: 'done',
    progress: 100,
    version: installed,
    currentVersion: installed,
    error: null,
  }
}
