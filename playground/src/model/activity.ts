import { reactive } from 'vue'
import type { Entry, Session } from './files'

export type JobDirection = 'up' | 'down'
export type JobStatus = 'running' | 'paused' | 'done' | 'failed' | 'waiting'
export type LogModule = 'connection' | 'files' | 'transfer' | 'exec' | 'app'
export type LogLevel = 'info' | 'warn' | 'error'
export type ConflictChoice = 'skip' | 'rename' | 'overwrite'

export interface Job {
  id: number
  name: string
  server: string
  path: string
  dir: JobDirection
  size: number
  progress: number
  status: JobStatus
  error?: string
  speed?: number
  eta?: number | null
}

export interface LogEntry {
  time: string
  level: LogLevel
  module: LogModule
  message: string
}

export interface LogModuleOption {
  value: 'all' | LogModule
  label: string
}

export const LOG_MODULE_OPTIONS: readonly LogModuleOption[] = [
  { value: 'all', label: '全部' },
  { value: 'connection', label: '连接' },
  { value: 'files', label: '文件' },
  { value: 'transfer', label: '传输' },
  { value: 'exec', label: '命令' },
  { value: 'app', label: '应用' },
]

export interface Activity {
  jobs: Job[]
  logs: LogEntry[]
  log(message: string, module?: LogModule, level?: LogLevel): void
  download(session: Session, entries: Entry[]): string
  upload(session: Session, name: string, dir: boolean): string
  toggle(id: number): void
  cancel(id: number): void
  retry(id: number): void
  online(server: string): boolean
  disconnect(server: string): void
  reconnect(server: string): void
  tick(): void
  clearFinished(server?: string): void
  resolveConflict(session: Session, name: string, dir: boolean, choice: ConflictChoice): string
}

const MAX_LOGS = 500
const TICK_BYTES = 8 * 1024 * 1024
const MAX_STEP = 25
const MIN_STEP = 1.5
const SAMPLE_JOB_STEP = 1
const SAMPLE_SIZE = 192 * 1024 * 1024
const DOWNLOAD_DIR_SIZE = 8 * 1024 * 1024
const UPLOAD_FILE_SIZE = 2_496_000
const UPLOAD_DIR_SIZE = 32 * 1024 * 1024
const TICK_SECONDS = 0.5
const CONSOLE_COMMANDS = ['cmd', 'powershell'] as const
const LOG_MODULE_VALUES: readonly LogModule[] = [
  'connection',
  'files',
  'transfer',
  'exec',
  'app',
]
const LOG_LEVEL_VALUES: readonly LogLevel[] = ['info', 'warn', 'error']

interface UploadTarget {
  session: Session
  folder: boolean
}

function pad2(value: number): string {
  return value < 10 ? `0${value}` : String(value)
}

function currentTime(): string {
  const now = new Date()
  return `${pad2(now.getHours())}:${pad2(now.getMinutes())}:${pad2(now.getSeconds())}`
}

function progressStep(job: Job): number {
  if (
    job.id === 1 &&
    job.dir === 'down' &&
    job.name === 'assets.tar.gz' &&
    job.server === 'serve1'
  ) {
    return SAMPLE_JOB_STEP
  }
  const bytes = Number.isFinite(job.size) && job.size > 0 ? job.size : 1
  return Math.min(MAX_STEP, Math.max(MIN_STEP, (TICK_BYTES / bytes) * 100))
}

function clampProgress(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.min(100, Math.max(0, value))
}

function estimateJob(job: Job): void {
  if (job.status !== 'running') {
    job.speed = 0
    job.eta = null
    return
  }
  const step = progressStep(job)
  const size = Number.isFinite(job.size) && job.size > 0 ? job.size : 0
  const speed = (size * (step / 100)) / TICK_SECONDS
  job.speed = Number.isFinite(speed) && speed > 0 ? speed : 0
  const remaining = Math.max(0, size * (1 - clampProgress(job.progress) / 100))
  job.eta =
    remaining <= 0 ? 0 : job.speed > 0 ? Math.ceil(remaining / job.speed) : null
}

export function uploadSize(dir: boolean): number {
  return dir ? UPLOAD_DIR_SIZE : UPLOAD_FILE_SIZE
}

export function formatSpeed(bps: number | null | undefined): string {
  if (typeof bps !== 'number' || !Number.isFinite(bps) || bps <= 0) return '—'
  if (bps < 1024) return `${Math.round(bps)} B/s`
  if (bps < 1024 * 1024) return `${(bps / 1024).toFixed(1)} KB/s`
  if (bps < 1024 * 1024 * 1024) return `${(bps / (1024 * 1024)).toFixed(1)} MB/s`
  return `${(bps / (1024 * 1024 * 1024)).toFixed(1)} GB/s`
}

export function formatEta(secs: number | null | undefined): string {
  if (secs === null || secs === undefined || !Number.isFinite(secs) || secs < 0) return '—'
  const value = Math.floor(secs)
  if (value === 0) return '剩 0 秒'
  if (value < 60) return `剩 ${value} 秒`
  if (value < 3600) return `剩 ${Math.floor(value / 60)} 分`
  if (value < 3600 * 100) return `剩 ${Math.floor(value / 3600)} 小时`
  return '剩 >99 小时'
}

export function filterLogs(
  entries: readonly LogEntry[],
  module: 'all' | LogModule,
  onlyErrors: boolean
): LogEntry[] {
  return entries.filter((entry) => {
    if (module !== 'all' && entry.module !== module) return false
    if (onlyErrors && entry.level === 'info') return false
    return true
  })
}

export function formatLogRows(entries: readonly LogEntry[]): string[] {
  return entries.map((entry) => `${entry.time} ${entry.level.toUpperCase()} ${entry.message}`)
}

function quoteRawValue(value: string): string {
  const safe = value.replace(/[\r\n]/g, ' ')
  if (safe === '') return '""'
  if (/[\s"=\\]/.test(safe)) {
    return `"${safe.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`
  }
  return safe
}

function rawEvent(name: string, fields: ReadonlyArray<readonly [string, string]>): string {
  const parts = [`event=${quoteRawValue(name)}`]
  for (const [key, value] of fields) {
    parts.push(`${key}=${quoteRawValue(value)}`)
  }
  return parts.join(' ')
}

function isValidName(name: string): boolean {
  return (
    typeof name === 'string' &&
    name.trim() !== '' &&
    name !== '.' &&
    name !== '..' &&
    !/[\\/]/.test(name)
  )
}

function splitExtension(name: string): [string, string] {
  const dot = name.lastIndexOf('.')
  if (dot <= 0 || dot === name.length - 1) return [name, '']
  return [name.slice(0, dot), name.slice(dot)]
}

function uniqueConflictName(
  session: Session,
  name: string,
  path: string
): string {
  const [base, ext] = splitExtension(name)
  for (let suffix = 1; suffix <= 9999; suffix += 1) {
    const candidate = `${base} (${suffix})${ext}`
    if (!session.exists(candidate, path)) return candidate
  }
  return ''
}

function createUploadEntry(session: Session, name: string, dir: boolean, path: string): string {
  try {
    const result = session.create(name, dir, uploadSize(dir), path)
    return typeof result === 'string' ? result : ''
  } catch {
    return '无法写入目标位置'
  }
}

function makeInitialJob(): Job {
  return {
    id: 1,
    name: 'assets.tar.gz',
    server: 'serve1',
    path: '/home/demo/transfer',
    dir: 'down',
    size: SAMPLE_SIZE,
    progress: 68,
    status: 'running',
  }
}

function makeInitialLogs(): LogEntry[] {
  return [
    {
      time: '10:26:11',
      level: 'info',
      module: 'connection',
      message: rawEvent('connected', [['host', 'serve1']]),
    },
    {
      time: '10:26:12',
      level: 'info',
      module: 'files',
      message: rawEvent('directory_listed', [['path', '/home/demo']]),
    },
    {
      time: '10:26:15',
      level: 'info',
      module: 'transfer',
      message: rawEvent('transfer_started', [['task', '1']]),
    },
  ]
}

export function consoleSuggestion(input: string): string {
  if (typeof input !== 'string') return ''
  const query = input.trim().toLowerCase()
  if (!query) return ''
  const candidates = query.includes('.')
    ? CONSOLE_COMMANDS.map((name) => `${name}.exe`)
    : [...CONSOLE_COMMANDS]
  return candidates.find((candidate) => candidate.startsWith(query)) ?? ''
}

export function createActivity(): Activity {
  const initialJob = makeInitialJob()
  estimateJob(initialJob)
  const jobs = reactive<Job[]>([initialJob])
  const logs = reactive<LogEntry[]>(makeInitialLogs())
  const offline = reactive(new Set<string>())
  const uploads = new Map<number, UploadTarget>()
  let nextId = 2

  function appendLog(message: string, module: LogModule = 'app', level: LogLevel = 'info'): void {
    const safeModule = LOG_MODULE_VALUES.includes(module) ? module : 'app'
    const safeLevel = LOG_LEVEL_VALUES.includes(level) ? level : 'info'
    logs.push({ time: currentTime(), level: safeLevel, module: safeModule, message })
    if (logs.length > MAX_LOGS) {
      logs.splice(0, logs.length - MAX_LOGS)
    }
  }

  function dispatch(server: string): void {
    if (offline.has(server)) return
    const hasActive = jobs.some(
      (job) => job.server === server && (job.status === 'running' || job.status === 'paused')
    )
    if (hasActive) return
    const next = jobs.find((job) => job.server === server && job.status === 'waiting')
    if (!next) return
    next.status = 'running'
    estimateJob(next)
    appendLog(
      rawEvent('transfer_started', [['task', String(next.id)]]),
      'transfer',
      'info'
    )
  }

  const activity: Activity = reactive({
    jobs,
    logs,
    log(message: string, module?: LogModule, level?: LogLevel): void {
      const hasModule = module !== undefined
      const safeModule =
        module !== undefined && LOG_MODULE_VALUES.includes(module) ? module : 'app'
      const safeLevel =
        level !== undefined && LOG_LEVEL_VALUES.includes(level) ? level : 'info'
      const text = typeof message === 'string' ? message : String(message)
      const normalized =
        hasModule && !text.startsWith('event=')
          ? rawEvent('log', [['message', text]])
          : text
      appendLog(normalized, safeModule, safeLevel)
    },
    download(session: Session, entries: Entry[]): string {
      if (!session || typeof session.server !== 'string' || !session.server) {
        return '会话不可用'
      }
      if (!Array.isArray(entries) || entries.length === 0) {
        return '请选择要下载的项目'
      }
      if (offline.has(session.server)) {
        return `服务器 ${session.server} 已断开，请先重连`
      }
      const valid = entries.filter(
        (entry): entry is Entry =>
          Boolean(entry) && typeof entry.name === 'string' && entry.name.length > 0
      )
      if (valid.length === 0) return '请选择要下载的项目'
      const path = typeof session.cwd === 'string' && session.cwd ? session.cwd : '/'
      for (const entry of valid) {
        const size = entry.dir
          ? DOWNLOAD_DIR_SIZE
          : Math.max(0, Math.floor(Number.isFinite(entry.size) ? entry.size : 0))
        const job: Job = {
          id: nextId++,
          name: entry.name,
          server: session.server,
          path,
          dir: 'down',
          size,
          progress: 0,
          status: 'waiting',
          speed: 0,
          eta: null,
        }
        jobs.push(job)
        appendLog(
          rawEvent('transfer_queued', [
            ['task', String(job.id)],
            ['dir', 'down'],
            ['kind', entry.dir ? 'folder' : 'file'],
            ['items', '1'],
            ['bytes', String(size)],
            ['name', entry.name],
          ]),
          'transfer',
          'info'
        )
      }
      dispatch(session.server)
      return ''
    },
    upload(session: Session, name: string, dir: boolean): string {
      if (!session || typeof session.server !== 'string' || !session.server) {
        return '会话不可用'
      }
      if (!isValidName(name)) return '请输入有效名称'
      if (offline.has(session.server)) {
        return `服务器 ${session.server} 已断开，请先重连`
      }
      const path = typeof session.cwd === 'string' && session.cwd ? session.cwd : '/'
      const existsInSession =
        typeof session.exists === 'function' && Boolean(session.exists(name, path))
      const pending = jobs.some(
        (job) =>
          job.dir === 'up' &&
          job.server === session.server &&
          job.path === path &&
          job.name === name &&
          job.status !== 'done'
      )
      if (existsInSession || pending) return '已存在同名项目'
      const job: Job = {
        id: nextId++,
        name,
        server: session.server,
        path,
        dir: 'up',
        size: uploadSize(dir),
        progress: 0,
        status: 'waiting',
        speed: 0,
        eta: null,
      }
      uploads.set(job.id, { session, folder: dir })
      jobs.push(job)
      appendLog(
        rawEvent('transfer_queued', [
          ['task', String(job.id)],
          ['dir', 'up'],
          ['kind', dir ? 'folder' : 'file'],
          ['items', '1'],
          ['bytes', String(job.size)],
          ['name', name],
        ]),
        'transfer',
        'info'
      )
      dispatch(session.server)
      return ''
    },
    toggle(id: number): void {
      const job = jobs.find((item) => item.id === id)
      if (!job) return
      if (job.status === 'running') {
        job.status = 'paused'
        estimateJob(job)
        appendLog(rawEvent('transfer_paused', [['task', String(job.id)]]), 'transfer', 'info')
      } else if (job.status === 'paused') {
        job.status = 'running'
        estimateJob(job)
        const offset = Math.floor(job.size * (clampProgress(job.progress) / 100))
        appendLog(
          rawEvent('transfer_resumed', [
            ['task', String(job.id)],
            ['offset', String(offset)],
          ]),
          'transfer',
          'info'
        )
      }
    },
    cancel(id: number): void {
      const index = jobs.findIndex((item) => item.id === id)
      if (index < 0) return
      const [job] = jobs.splice(index, 1)
      uploads.delete(id)
      const finished = job.status === 'done' || job.status === 'failed'
      appendLog(
        finished
          ? rawEvent('transfer_removed', [
              ['task', String(job.id)],
              ['cleanup', 'ok'],
            ])
          : rawEvent('transfer_cancelled', [['task', String(job.id)]]),
        'transfer',
        'info'
      )
      dispatch(job.server)
    },
    retry(id: number): void {
      const job = jobs.find((item) => item.id === id)
      if (!job || job.status !== 'failed') return
      job.status = 'waiting'
      job.progress = 0
      job.speed = 0
      job.eta = null
      delete job.error
      appendLog(
        rawEvent('transfer_retry', [
          ['task', String(job.id)],
          ['attempt', '1'],
        ]),
        'transfer',
        'warn'
      )
      dispatch(job.server)
    },
    online(server: string): boolean {
      return !offline.has(server)
    },
    disconnect(server: string): void {
      if (offline.has(server)) return
      offline.add(server)
      for (const job of jobs) {
        if (job.server === server && job.status === 'running') {
          job.speed = 0
          job.eta = null
        }
      }
      appendLog(
        rawEvent('disconnected', [
          ['host', server],
          ['reason', 'connection_lost'],
        ]),
        'connection',
        'warn'
      )
    },
    reconnect(server: string): void {
      if (!offline.delete(server)) return
      for (const job of jobs) {
        if (job.server === server && job.status === 'running') {
          estimateJob(job)
        }
      }
      appendLog(rawEvent('connected', [['host', server]]), 'connection', 'info')
      dispatch(server)
    },
    tick(): void {
      const servers = new Set<string>()
      for (const job of jobs) {
        servers.add(job.server)
        if (job.status !== 'running') continue
        if (offline.has(job.server)) {
          job.speed = 0
          job.eta = null
          continue
        }
        job.progress = clampProgress(job.progress + progressStep(job))
        if (job.progress < 100) {
          estimateJob(job)
          continue
        }
        job.progress = 100
        job.speed = 0
        job.eta = null
        if (job.dir === 'down') {
          job.status = 'done'
          appendLog(
            rawEvent('transfer_finished', [
              ['task', String(job.id)],
              ['bytes', String(job.size)],
            ]),
            'transfer',
            'info'
          )
          continue
        }
        const target = uploads.get(job.id)
        let error = ''
        if (!target) {
          error = '上传目标不可用'
        } else {
          try {
            error = target.session.create(job.name, target.folder, job.size, job.path) || ''
          } catch {
            error = '无法写入目标目录'
          }
        }
        if (error) {
          job.status = 'failed'
          job.error = error
          appendLog(
            rawEvent('transfer_failed', [
              ['task', String(job.id)],
              ['stage', 'finish'],
              ['kind', 'upload_failed'],
            ]),
            'transfer',
            'error'
          )
        } else {
          job.status = 'done'
          delete job.error
          uploads.delete(job.id)
          appendLog(
            rawEvent('transfer_finished', [
              ['task', String(job.id)],
              ['bytes', String(job.size)],
            ]),
            'transfer',
            'info'
          )
        }
      }
      for (const server of servers) {
        dispatch(server)
      }
    },
    clearFinished(server?: string): void {
      let removed = 0
      for (let index = jobs.length - 1; index >= 0; index -= 1) {
        const job = jobs[index]
        if (!job) continue
        if (job.status !== 'done' && job.status !== 'failed') continue
        if (server && job.server !== server) continue
        jobs.splice(index, 1)
        uploads.delete(job.id)
        removed += 1
      }
      if (removed > 0) {
        appendLog(
          rawEvent('transfer_cleared', [['count', String(removed)]]),
          'transfer',
          'info'
        )
      }
    },
    resolveConflict(
      session: Session,
      name: string,
      dir: boolean,
      choice: ConflictChoice
    ): string {
      if (!session || typeof session.server !== 'string' || !session.server) {
        return '会话不可用'
      }
      if (!isValidName(name)) return '请输入有效名称'
      if (offline.has(session.server)) {
        return `服务器 ${session.server} 已断开，请先重连`
      }
      const path = typeof session.cwd === 'string' && session.cwd ? session.cwd : '/'
      if (choice === 'skip') {
        appendLog(
          rawEvent('transfer_conflict', [
            ['choice', 'skip'],
            ['apply_all', 'false'],
          ]),
          'transfer',
          'info'
        )
        return ''
      }
      if (choice === 'rename') {
        const unique = uniqueConflictName(session, name, path)
        if (!unique) return '无法生成唯一名称'
        const error = createUploadEntry(session, unique, dir, path)
        if (error) return error
        appendLog(
          rawEvent('transfer_conflict', [
            ['choice', 'rename'],
            ['apply_all', 'false'],
          ]),
          'transfer',
          'info'
        )
        return ''
      }
      if (choice !== 'overwrite') return '无效的处理方式'
      const exists =
        typeof session.exists === 'function' ? Boolean(session.exists(name, path)) : false
      if (!exists) {
        const error = createUploadEntry(session, name, dir, path)
        if (error) return error
        appendLog(
          rawEvent('transfer_conflict', [
            ['choice', 'overwrite'],
            ['apply_all', 'false'],
          ]),
          'transfer',
          'info'
        )
        return ''
      }
      const target = Array.isArray(session.rows)
        ? session.rows.find((entry) => entry.name === name)
        : undefined
      if (!target) return '无法确认目标内容，不能覆盖'
      if (target.dir) {
        appendLog(
          rawEvent('transfer_conflict_rejected', [
            ['choice', 'overwrite'],
            ['reason', 'target_directory'],
          ]),
          'transfer',
          'warn'
        )
        return '不能覆盖已存在的文件夹'
      }
      const removeError =
        typeof session.remove === 'function' ? session.remove([name]) : '无法移除目标项目'
      if (removeError) return removeError
      const createError = createUploadEntry(session, name, dir, path)
      if (createError) {
        try {
          session.create(name, false, target.size, path)
        } catch {
          // 恢复原文件失败时保持错误返回，不掩盖原始写入错误
        }
        return createError
      }
      appendLog(
        rawEvent('transfer_conflict', [
          ['choice', 'overwrite'],
          ['apply_all', 'false'],
        ]),
        'transfer',
        'info'
      )
      return ''
    },
  })

  return activity
}
