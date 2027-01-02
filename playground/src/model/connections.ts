import { reactive } from 'vue'

export type AuthMethod = 'password' | 'private-key'
export type DialogMode = 'new' | 'edit' | 'connect'
export type ConnectPhase = 'connecting' | 'hostkey' | 'authenticating'
export type HostKeyKind = 'unknown' | 'changed'
export type ConnectSource = 'home' | 'dialog'

export const DEMO_KEY_PATH = 'C:\\Users\\demo\\.ssh\\id_ed25519_demo'
export const DEMO_PASSWORD_PLACEHOLDER = '占位示例 · 不接受真实密码'
export const DEMO_PASSPHRASE_PLACEHOLDER = '占位示例 · 不接受真实口令'
export const FAILED_TIMEOUT_HOST = '192.0.2.99'
export const FAILED_AUTH_HOST = '192.0.2.98'
export const LAB_SAVED_FINGERPRINT =
  'SHA256:9b1e0d77c2a5f4e3d2c1b0a9f8e7d6c5b4a3e8a2f0d1c2b3a4e5f6a7b8c9d0e1'

const HOST_KEY_CANCELLED = '已取消主机密钥确认，连接已中止'
const LAB_HOST = '192.0.2.30'
const LAB_PORT = 2222

export interface Profile {
  id: string
  name: string
  host: string
  port: number
  username: string
  auth: AuthMethod
  keyPath: string
  rememberPassword: boolean
  rememberPassphrase: boolean
  lastUsedAt: string | null
}

export interface KnownHost {
  fingerprint: string
  changed?: boolean
  current?: string
}

export interface Draft {
  name: string
  host: string
  port: string
  username: string
  auth: AuthMethod
  keyPath: string
  rememberPassword: boolean
  rememberPassphrase: boolean
}

export interface FieldErrors {
  host?: string
  port?: string
  username?: string
  keyPath?: string
}

export interface DraftValidation {
  valid: boolean
  errors: FieldErrors
  nameError: string
  normalized?: {
    name: string
    host: string
    port: number
    username: string
    keyPath: string
  }
}

export interface DialogState {
  mode: DialogMode
  profileId: string | null
  draft: Draft
  errors: FieldErrors
  nameError: string
  formError: string
  connecting: boolean
}

export interface PendingConnect {
  profileId: string
  name: string
  endpoint: string
  source: ConnectSource
  phase: ConnectPhase
  progress: number
}

export interface HostKeyPrompt {
  profileId: string
  name: string
  host: string
  port: number
  endpoint: string
  kind: HostKeyKind
  savedFingerprint?: string
  currentFingerprint: string
  armed: boolean
}

export interface DeleteState {
  id: string
  name: string
}

export interface ErrorBanner {
  profileId?: string
  name: string
  message: string
  kind: 'error' | 'cancelled'
}

export interface ConnectionHooks {
  connect(server: string): void
  notify(text: string): void
  cancel(): void
}

export interface ConnectionsStore {
  profiles: Profile[]
  knownHosts: Record<string, KnownHost>
  servers: string[]
  pending: PendingConnect | null
  hostKey: HostKeyPrompt | null
  dialog: DialogState | null
  deleteTarget: DeleteState | null
  error: ErrorBanner | null
  setServers(servers: string[]): void
  isConnected(name: string): boolean
  connectProfile(id: string): void
  duplicate(id: string): void
  requestDelete(id: string): void
  confirmDelete(): void
  cancelDelete(): void
  openNew(): void
  openEdit(id: string): void
  closeDialog(): void
  setDialogAuth(method: AuthMethod): void
  toggleRemember(kind: 'password' | 'passphrase'): void
  fillSampleKey(): void
  clearDialogError(field: 'name' | 'host' | 'port' | 'username' | 'keyPath'): void
  submitDialog(): void
  cancelPending(): void
  tick(): void
  pressHostKeyPrimary(): void
  cancelHostKey(): void
  dismissError(): void
  reset(): void
}

const BASE64_CHARS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'

export function demoFingerprint(host: string, port: number): string {
  const seed = `${host.trim().toLowerCase()}:${port}`
  let hash = 2166136261
  let output = ''
  for (let index = 0; index < 43; index += 1) {
    for (let i = 0; i < seed.length; i += 1) {
      hash ^= seed.charCodeAt(i)
      hash = Math.imul(hash, 16777619) >>> 0
    }
    hash ^= (index + 1) * 2654435761
    hash = Math.imul(hash, 16777619) >>> 0
    output += BASE64_CHARS[hash % BASE64_CHARS.length]
  }
  return `SHA256:${output}`
}

export function abbreviateFingerprint(fingerprint: string): string {
  if (!fingerprint.startsWith('SHA256:')) return fingerprint
  const body = fingerprint.slice('SHA256:'.length)
  if (body.length <= 18) return fingerprint
  return `SHA256:${body.slice(0, 12)}…${body.slice(-6)}`
}

export function formatEndpoint(host: string, port: number): string {
  const trimmed = host.trim()
  if (trimmed.includes(':') && !trimmed.startsWith('[')) {
    return `[${trimmed}]:${port}`
  }
  return `${trimmed}:${port}`
}

export function isExampleHost(host: string): boolean {
  const value = host.trim().toLowerCase()
  if (/^192\.0\.2\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)$/.test(value)) return true
  return /^([a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+(example|example\.com|example\.net|example\.org)$/.test(
    value,
  )
}

export function createInitialProfiles(): Profile[] {
  return [
    {
      id: 'p-serve1',
      name: 'serve1',
      host: '192.0.2.10',
      port: 22,
      username: 'demo',
      auth: 'password',
      keyPath: '',
      rememberPassword: true,
      rememberPassphrase: false,
      lastUsedAt: '2026-12-31 20:15',
    },
    {
      id: 'p-dev-box',
      name: 'dev-box',
      host: '192.0.2.21',
      port: 22,
      username: 'demo',
      auth: 'private-key',
      keyPath: DEMO_KEY_PATH,
      rememberPassword: false,
      rememberPassphrase: true,
      lastUsedAt: '2026-12-31 19:42',
    },
    {
      id: 'p-lab',
      name: 'lab',
      host: LAB_HOST,
      port: LAB_PORT,
      username: 'demo',
      auth: 'password',
      keyPath: '',
      rememberPassword: false,
      rememberPassphrase: false,
      lastUsedAt: '2026-12-30 09:10',
    },
  ]
}

function knownKey(host: string, port: number): string {
  return `${host.trim().toLowerCase()}:${port}`
}

function initialKnownHosts(): Record<string, KnownHost> {
  return {
    [knownKey('192.0.2.10', 22)]: { fingerprint: demoFingerprint('192.0.2.10', 22) },
    [knownKey('192.0.2.21', 22)]: { fingerprint: demoFingerprint('192.0.2.21', 22) },
    [knownKey(LAB_HOST, LAB_PORT)]: {
      fingerprint: LAB_SAVED_FINGERPRINT,
      changed: true,
      current: demoFingerprint(LAB_HOST, LAB_PORT),
    },
  }
}

export function draftFromProfile(profile: Profile): Draft {
  return {
    name: profile.name,
    host: profile.host,
    port: String(profile.port),
    username: profile.username,
    auth: profile.auth,
    keyPath: profile.keyPath,
    rememberPassword: profile.rememberPassword,
    rememberPassphrase: profile.rememberPassphrase,
  }
}

export function emptyDraft(): Draft {
  return {
    name: '',
    host: '',
    port: '22',
    username: '',
    auth: 'password',
    keyPath: '',
    rememberPassword: true,
    rememberPassphrase: false,
  }
}

export function validateDraft(
  draft: Draft,
  profiles: Profile[],
  editingId: string | null = null,
  editingConnected = false,
): DraftValidation {
  const errors: FieldErrors = {}
  const host = draft.host.trim()
  if (!host) {
    errors.host = '请输入主机地址'
  } else if (/\s/.test(host)) {
    errors.host = '主机地址不能包含空格'
  } else if (!isExampleHost(host)) {
    errors.host = '演示仅接受示例地址（192.0.2.x 或 *.example）'
  }

  const portText = draft.port.trim()
  let port = 0
  if (!portText) {
    errors.port = '请输入端口号'
  } else if (!/^\d+$/.test(portText)) {
    errors.port = '端口号必须是 1–65535 之间的数字'
  } else {
    port = Number(portText)
    if (!Number.isFinite(port) || port < 1 || port > 65535) {
      errors.port = '端口号必须是 1–65535 之间的数字'
    }
  }

  const username = draft.username.trim()
  if (!username) {
    errors.username = '请输入用户名'
  } else if (/\s/.test(username)) {
    errors.username = '用户名不能包含空格'
  }

  const keyPath = draft.keyPath.trim()
  if (draft.auth === 'private-key' && !keyPath) {
    errors.keyPath = '请选择私钥文件'
  }

  const existing = editingId ? profiles.find((profile) => profile.id === editingId) : undefined
  let name = draft.name.trim()
  if (!name && username && host) name = `${username}@${host}`
  let nameError = ''
  if (editingId && existing && editingConnected && name !== existing.name) {
    nameError = '已连接的服务器不能改名，请先关闭对应标签页'
  } else if (
    name &&
    profiles.some(
      (profile) => profile.id !== editingId && profile.name.toLowerCase() === name.toLowerCase(),
    )
  ) {
    nameError = '已存在同名连接'
  }

  const valid = Object.keys(errors).length === 0 && nameError === ''
  if (!valid) return { valid: false, errors, nameError }

  return {
    valid: true,
    errors,
    nameError,
    normalized: {
      name: name || `${username}@${host}`,
      host,
      port,
      username,
      keyPath: draft.auth === 'private-key' ? keyPath : '',
    },
  }
}

export function phaseLabel(phase: ConnectPhase): string {
  switch (phase) {
    case 'connecting':
      return '正在连接…'
    case 'hostkey':
      return '正在等待确认主机指纹…'
    case 'authenticating':
      return '正在认证…'
  }
}

export function recentProfiles(profiles: Profile[], limit = 2): Profile[] {
  return profiles
    .filter((profile) => typeof profile.lastUsedAt === 'string' && profile.lastUsedAt !== '')
    .slice()
    .sort((a, b) => (b.lastUsedAt ?? '').localeCompare(a.lastUsedAt ?? ''))
    .slice(0, limit)
}

function pad2(value: number): string {
  return value < 10 ? `0${value}` : String(value)
}

function formatNow(): string {
  const now = new Date()
  return `${now.getFullYear()}-${pad2(now.getMonth() + 1)}-${pad2(now.getDate())} ${pad2(
    now.getHours(),
  )}:${pad2(now.getMinutes())}`
}

export function createConnections(hooks: Partial<ConnectionHooks> = {}): ConnectionsStore {
  const connectHook = hooks.connect ?? (() => {})
  const notifyHook = hooks.notify ?? (() => {})
  const cancelHook = hooks.cancel ?? (() => {})

  const profiles = reactive<Profile[]>(createInitialProfiles())
  const knownHosts = reactive<Record<string, KnownHost>>(initialKnownHosts())
  let nextId = 4

  let store!: ConnectionsStore

  function findProfile(id: string): Profile | undefined {
    return store.profiles.find((profile) => profile.id === id)
  }

  function notify(text: string): void {
    notifyHook(text)
  }

  function ensureIdle(): boolean {
    if (store.pending) {
      notify('正在连接其他主机，请稍候')
      return false
    }
    return true
  }

  function openDialog(mode: DialogMode, profile?: Profile): void {
    store.dialog = {
      mode,
      profileId: profile ? profile.id : null,
      draft: profile ? draftFromProfile(profile) : emptyDraft(),
      errors: {},
      nameError: '',
      formError: '',
      connecting: false,
    }
  }

  function startConnect(profile: Profile, source: ConnectSource): void {
    store.hostKey = null
    store.pending = {
      profileId: profile.id,
      name: profile.name,
      endpoint: formatEndpoint(profile.host, profile.port),
      source,
      phase: 'connecting',
      progress: 8,
    }
  }

  function hostKeyFor(profile: Profile): Omit<HostKeyPrompt, 'profileId' | 'name' | 'endpoint' | 'armed'> | null {
    const key = knownKey(profile.host, profile.port)
    const known = store.knownHosts[key]
    const current = demoFingerprint(profile.host, profile.port)
    if (!known) {
      return { host: profile.host, port: profile.port, kind: 'unknown', currentFingerprint: current }
    }
    if (known.changed) {
      return {
        host: profile.host,
        port: profile.port,
        kind: 'changed',
        savedFingerprint: known.fingerprint,
        currentFingerprint: known.current ?? current,
      }
    }
    return null
  }

  function failConnect(pending: PendingConnect, message: string): void {
    store.pending = null
    store.hostKey = null
    if (pending.source === 'dialog' && store.dialog) {
      store.dialog.connecting = false
      store.dialog.formError = message
      return
    }
    store.error = {
      profileId: pending.profileId,
      name: pending.name,
      message,
      kind: 'error',
    }
    notify(message)
  }

  function finishConnect(profile: Profile): void {
    store.pending = null
    store.hostKey = null
    store.error = null
    profile.lastUsedAt = formatNow()
    if (store.dialog) store.dialog = null
    connectHook(profile.name)
    notify(`已连接 ${profile.name}`)
  }

  function uniqueCopyName(base: string): string {
    const taken = (candidate: string): boolean =>
      store.profiles.some((profile) => profile.name.trim() === candidate)
    const first = `${base} 副本`
    if (!taken(first)) return first
    for (let n = 2; n < 10000; n += 1) {
      const candidate = `${base} 副本 ${n}`
      if (!taken(candidate)) return candidate
    }
    return first
  }

  function nextProfileId(): string {
    let candidate = `p-${nextId}`
    while (store.profiles.some((profile) => profile.id === candidate)) {
      nextId += 1
      candidate = `p-${nextId}`
    }
    nextId += 1
    return candidate
  }

  store = reactive({
    profiles,
    knownHosts,
    servers: [] as string[],
    pending: null as PendingConnect | null,
    hostKey: null as HostKeyPrompt | null,
    dialog: null as DialogState | null,
    deleteTarget: null as DeleteState | null,
    error: null as ErrorBanner | null,

    setServers(servers: string[]): void {
      store.servers = Array.isArray(servers) ? [...servers] : []
    },

    isConnected(name: string): boolean {
      return store.servers.includes(name)
    },

    connectProfile(id: string): void {
      if (!ensureIdle()) return
      const profile = findProfile(id)
      if (!profile) return
      store.error = null
      if (store.isConnected(profile.name)) {
        notify(`已切换到 ${profile.name}`)
        connectHook(profile.name)
        return
      }
      if (profile.auth === 'password' && !profile.rememberPassword) {
        openDialog('connect', profile)
        return
      }
      startConnect(profile, 'home')
    },

    duplicate(id: string): void {
      const source = findProfile(id)
      if (!source) return
      const name = uniqueCopyName(source.name)
      const copy: Profile = {
        id: nextProfileId(),
        name,
        host: source.host,
        port: source.port,
        username: source.username,
        auth: source.auth,
        keyPath: source.keyPath,
        rememberPassword: false,
        rememberPassphrase: false,
        lastUsedAt: null,
      }
      store.profiles.push(copy)
      notify(`已复制配置：${name}`)
    },

    requestDelete(id: string): void {
      const profile = findProfile(id)
      if (!profile) return
      if (store.isConnected(profile.name)) {
        notify('已连接的服务器不能删除，请先关闭对应标签页')
        return
      }
      if (store.pending && store.pending.profileId === id) {
        notify('正在连接该主机，请先取消连接')
        return
      }
      store.deleteTarget = { id: profile.id, name: profile.name }
    },

    confirmDelete(): void {
      const target = store.deleteTarget
      if (!target) return
      const index = store.profiles.findIndex((profile) => profile.id === target.id)
      if (index < 0) {
        store.deleteTarget = null
        return
      }
      const profile = store.profiles[index]
      if (!profile) {
        store.deleteTarget = null
        return
      }
      if (store.isConnected(profile.name)) {
        store.deleteTarget = null
        notify('已连接的服务器不能删除，请先关闭对应标签页')
        return
      }
      if (store.pending && store.pending.profileId === profile.id) {
        store.deleteTarget = null
        notify('正在连接该主机，请先取消连接')
        return
      }
      store.profiles.splice(index, 1)
      store.deleteTarget = null
      if (store.dialog && store.dialog.profileId === profile.id) store.dialog = null
      notify(`已删除连接：${target.name}`)
    },

    cancelDelete(): void {
      store.deleteTarget = null
    },

    openNew(): void {
      if (!ensureIdle()) return
      store.error = null
      openDialog('new')
    },

    openEdit(id: string): void {
      if (!ensureIdle()) return
      const profile = findProfile(id)
      if (!profile) return
      store.error = null
      openDialog('edit', profile)
    },

    closeDialog(): void {
      const dialog = store.dialog
      if (!dialog) return
      if (store.pending && store.pending.source === 'dialog') {
        store.pending = null
        store.hostKey = null
        store.dialog = null
        cancelHook()
        return
      }
      store.dialog = null
    },

    setDialogAuth(method: AuthMethod): void {
      const dialog = store.dialog
      if (!dialog || dialog.connecting || dialog.draft.auth === method) return
      dialog.draft.auth = method
      dialog.errors = {}
      dialog.formError = ''
    },

    toggleRemember(kind: 'password' | 'passphrase'): void {
      const dialog = store.dialog
      if (!dialog || dialog.connecting) return
      if (kind === 'password') dialog.draft.rememberPassword = !dialog.draft.rememberPassword
      else dialog.draft.rememberPassphrase = !dialog.draft.rememberPassphrase
    },

    fillSampleKey(): void {
      const dialog = store.dialog
      if (!dialog || dialog.connecting) return
      dialog.draft.keyPath = DEMO_KEY_PATH
      delete dialog.errors.keyPath
      dialog.formError = ''
      notify('已填入示例私钥路径（仅演示）')
    },

    clearDialogError(field: 'name' | 'host' | 'port' | 'username' | 'keyPath'): void {
      const dialog = store.dialog
      if (!dialog) return
      if (field === 'name') dialog.nameError = ''
      else delete dialog.errors[field]
    },

    submitDialog(): void {
      const dialog = store.dialog
      if (!dialog || dialog.connecting || store.pending || store.hostKey) return
      const existing = dialog.profileId ? findProfile(dialog.profileId) : undefined
      const editingConnected = existing ? store.isConnected(existing.name) : false
      const validation = validateDraft(dialog.draft, store.profiles, dialog.profileId, editingConnected)
      if (!validation.valid || !validation.normalized) {
        dialog.errors = validation.errors
        dialog.nameError = validation.nameError
        dialog.formError = ''
        return
      }
      const normalized = validation.normalized
      const draft = dialog.draft
      let profile: Profile
      if (existing) {
        existing.name = normalized.name
        existing.host = normalized.host
        existing.port = normalized.port
        existing.username = normalized.username
        existing.auth = draft.auth
        existing.keyPath = draft.auth === 'private-key' ? normalized.keyPath : ''
        existing.rememberPassword = draft.auth === 'password' ? draft.rememberPassword : false
        existing.rememberPassphrase = draft.auth === 'private-key' ? draft.rememberPassphrase : false
        profile = existing
      } else {
        profile = {
          id: nextProfileId(),
          name: normalized.name,
          host: normalized.host,
          port: normalized.port,
          username: normalized.username,
          auth: draft.auth,
          keyPath: draft.auth === 'private-key' ? normalized.keyPath : '',
          rememberPassword: draft.auth === 'password' ? draft.rememberPassword : false,
          rememberPassphrase: draft.auth === 'private-key' ? draft.rememberPassphrase : false,
          lastUsedAt: null,
        }
        store.profiles.push(profile)
        if (store.dialog) {
          store.dialog.profileId = profile.id
          if (store.dialog.mode === 'new') store.dialog.mode = 'edit'
        }
      }
      const activeDialog = store.dialog
      if (activeDialog) {
        activeDialog.errors = {}
        activeDialog.nameError = ''
        activeDialog.formError = ''
        activeDialog.connecting = true
      }
      store.error = null
      startConnect(profile, 'dialog')
    },

    cancelPending(): void {
      const pending = store.pending
      if (!pending) return
      if (store.dialog && store.dialog.connecting) {
        store.pending = null
        store.hostKey = null
        store.dialog = null
        cancelHook()
        return
      }
      store.pending = null
      store.hostKey = null
      store.error = {
        profileId: pending.profileId,
        name: pending.name,
        message: '连接已取消',
        kind: 'cancelled',
      }
      notify('连接已取消')
      cancelHook()
    },

    tick(): void {
      if (store.hostKey) return
      const pending = store.pending
      if (!pending) return
      const profile = findProfile(pending.profileId)
      if (!profile) {
        store.pending = null
        store.hostKey = null
        return
      }
      if (pending.phase === 'hostkey') return
      if (pending.phase === 'connecting') {
        pending.progress = Math.min(44, pending.progress + 12)
        if (pending.progress < 44) return
        if (profile.host.trim() === FAILED_TIMEOUT_HOST) {
          failConnect(pending, '连接超时，请检查主机地址或网络')
          return
        }
        const prompt = hostKeyFor(profile)
        if (prompt) {
          store.hostKey = {
            profileId: profile.id,
            name: profile.name,
            endpoint: formatEndpoint(profile.host, profile.port),
            ...prompt,
            armed: false,
          }
          pending.phase = 'hostkey'
          pending.progress = 48
          return
        }
        pending.phase = 'authenticating'
        pending.progress = 54
        return
      }
      pending.progress = Math.min(100, pending.progress + 16)
      if (pending.progress < 100) return
      if (profile.host.trim() === FAILED_AUTH_HOST) {
        failConnect(pending, '认证失败，请检查用户名或密码')
        return
      }
      finishConnect(profile)
    },

    pressHostKeyPrimary(): void {
      const prompt = store.hostKey
      if (!prompt) return
      if (prompt.kind === 'changed' && !prompt.armed) {
        prompt.armed = true
        return
      }
      const pending = store.pending
      const profile = pending ? findProfile(pending.profileId) : undefined
      const key = knownKey(prompt.host, prompt.port)
      store.knownHosts[key] = { fingerprint: prompt.currentFingerprint }
      store.hostKey = null
      if (pending) {
        pending.phase = 'authenticating'
        pending.progress = 54
      }
      if (!profile) {
        store.pending = null
      }
    },

    cancelHostKey(): void {
      const prompt = store.hostKey
      if (!prompt) return
      const pending = store.pending
      store.hostKey = null
      if (pending && pending.source === 'dialog' && store.dialog) {
        store.pending = null
        store.dialog.connecting = false
        store.dialog.formError = HOST_KEY_CANCELLED
        cancelHook()
        return
      }
      store.pending = null
      store.error = {
        profileId: prompt.profileId,
        name: prompt.name,
        message: HOST_KEY_CANCELLED,
        kind: 'cancelled',
      }
      notify(HOST_KEY_CANCELLED)
      cancelHook()
    },

    dismissError(): void {
      store.error = null
    },

    reset(): void {
      store.profiles.splice(0, store.profiles.length, ...createInitialProfiles())
      for (const key of Object.keys(store.knownHosts)) delete store.knownHosts[key]
      for (const [key, value] of Object.entries(initialKnownHosts())) {
        store.knownHosts[key] = { ...value }
      }
      store.pending = null
      store.hostKey = null
      store.dialog = null
      store.deleteTarget = null
      store.error = null
      nextId = 4
    },
  }) as ConnectionsStore

  return store
}
