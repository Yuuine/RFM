import { describe, expect, it } from 'vitest'
import { computed, createSSRApp, isReactive } from 'vue'
import { renderToString } from 'vue/server-renderer'
import ActiveJob from '../components/ActiveJob.vue'
import ActivityDrawer from '../components/ActivityDrawer.vue'
import ConflictDialog from '../components/activity/ConflictDialog.vue'
import {
  createActivity,
  consoleSuggestion,
  filterLogs,
  formatEta,
  formatLogRows,
  formatSpeed,
  LOG_MODULE_OPTIONS,
  uploadSize,
} from './activity'
import type { Job } from './activity'
import { createSession, formatSize } from './files'
import type { Entry, Session } from './files'

interface StubSessionOptions {
  server?: string
  cwd?: string
  existing?: string[]
  failCreate?: boolean
}

interface StubSession {
  session: Session
  stub: { server: string; cwd: string; exists: (name: string, path?: string) => boolean; create: (name: string, dir: boolean, size?: number, path?: string) => string }
  created: Array<{ name: string; dir: boolean; size?: number; path?: string }>
  setFailCreate: (value: boolean) => void
}

function makeSession(options: StubSessionOptions = {}): StubSession {
  const entries = new Map<string, { name: string; dir: boolean; size: number }>()
  const initialCwd = options.cwd ?? '/home/demo'
  for (const name of options.existing ?? []) {
    entries.set(`${initialCwd}\u0000${name}`, { name, dir: false, size: 0 })
  }
  let failCreate = options.failCreate ?? false
  const created: StubSession['created'] = []
  const stub: StubSession['stub'] = {
    server: options.server ?? 'serve1',
    cwd: initialCwd,
    exists(name: string, path?: string): boolean {
      return entries.has(`${path ?? stub.cwd}\u0000${name}`)
    },
    create(name: string, dir: boolean, size = 0, path?: string): string {
      created.push({ name, dir, size, path })
      if (failCreate) return '模拟写入失败'
      const key = `${path ?? stub.cwd}\u0000${name}`
      if (entries.has(key)) return '同名项已存在'
      entries.set(key, { name, dir, size })
      return ''
    },
  }
  return {
    session: stub as unknown as Session,
    stub,
    created,
    setFailCreate(value: boolean): void {
      failCreate = value
    },
  }
}

function makeEntry(name: string, dir = false, size = 1024): Entry {
  return { name, dir, size, time: '2026-12-31 20:15', mode: dir ? '0755' : '0644' }
}

function runUntil(activity: ReturnType<typeof createActivity>, predicate: () => boolean, limit = 200): void {
  for (let i = 0; i < limit && !predicate(); i += 1) {
    activity.tick()
  }
  expect(predicate()).toBe(true)
}

function findJob(activity: ReturnType<typeof createActivity>, id: number): Job {
  const job = activity.jobs.find((item) => item.id === id)
  expect(job).toBeTruthy()
  return job as Job
}

describe('activity model', () => {
  it('creates an isolated reactive state with the initial serve1 download and logs', () => {
    const activity = createActivity()
    const other = createActivity()
    expect(isReactive(activity)).toBe(true)
    expect(activity.jobs).toHaveLength(1)
    const sample = activity.jobs[0]
    expect(sample.name).toBe('assets.tar.gz')
    expect(sample.server).toBe('serve1')
    expect(sample.path).toBe('/home/demo/transfer')
    expect(sample.dir).toBe('down')
    expect(sample.progress).toBe(68)
    expect(sample.status).toBe('running')
    expect(sample.size).toBeGreaterThan(0)
    expect(activity.logs).toHaveLength(3)
    expect(activity.logs.map((entry) => entry.message)).toEqual([
      'event=connected host=serve1',
      'event=directory_listed path=/home/demo',
      'event=transfer_started task=1',
    ])
    expect(activity.logs.map((entry) => entry.module)).toEqual([
      'connection',
      'files',
      'transfer',
    ])
    expect(activity.logs.every((entry) => entry.level === 'info')).toBe(true)
    expect(sample.speed).toBeGreaterThan(0)
    expect(sample.eta).toBeGreaterThan(0)
    expect(activity.online('serve1')).toBe(true)
    expect(activity.online('dev-box')).toBe(true)

    activity.tick()
    expect(activity.jobs[0].progress).toBeGreaterThan(68)
    expect(other.jobs[0].progress).toBe(68)
    activity.log('独立日志')
    expect(activity.logs[activity.logs.length - 1]).toMatchObject({
      module: 'app',
      level: 'info',
      message: '独立日志',
    })
    expect(other.logs).toHaveLength(3)
  })

  it('suggests console commands by prefix without changing case rules', () => {
    expect(consoleSuggestion('cm')).toBe('cmd')
    expect(consoleSuggestion(' CMD ')).toBe('cmd')
    expect(consoleSuggestion('power')).toBe('powershell')
    expect(consoleSuggestion('PowerShell')).toBe('powershell')
    expect(consoleSuggestion('cmd.')).toBe('cmd.exe')
    expect(consoleSuggestion('CMD.E')).toBe('cmd.exe')
    expect(consoleSuggestion('powershell.e')).toBe('powershell.exe')
    expect(consoleSuggestion('powershell.exe')).toBe('powershell.exe')
    expect(consoleSuggestion('')).toBe('')
    expect(consoleSuggestion('   ')).toBe('')
    expect(consoleSuggestion('ssh')).toBe('')
    expect(consoleSuggestion('cmd.x')).toBe('')
  })

  it('stages downloads per server and finishes queued jobs in order', () => {
    const activity = createActivity()
    const { session } = makeSession()
    expect(activity.download(session, [])).not.toBe('')

    const result = activity.download(session, [
      makeEntry('report.pdf', false, 1024 * 1024),
      makeEntry('photos', true),
    ])
    expect(result).toBe('')
    expect(activity.jobs).toHaveLength(3)
    const [sample, first, second] = activity.jobs
    expect(sample.status).toBe('running')
    expect(first.status).toBe('waiting')
    expect(second.status).toBe('waiting')
    expect(first.path).toBe('/home/demo')
    expect(second.dir).toBe('down')
    expect(second.size).toBeGreaterThan(0)

    activity.tick()
    expect(first.status).toBe('waiting')
    runUntil(activity, () => sample.status === 'done')
    expect(sample.progress).toBe(100)
    expect(first.status).toBe('running')
    expect(second.status).toBe('waiting')

    runUntil(activity, () => activity.jobs.every((job) => job.status === 'done'))
    expect(activity.jobs.map((job) => job.status)).toEqual(['done', 'done', 'done'])
    expect(activity.logs.some((entry) => entry.message.startsWith('event=transfer_queued'))).toBe(
      true
    )
    expect(activity.logs.some((entry) => entry.message.includes('report.pdf'))).toBe(true)
    expect(activity.logs.some((entry) => entry.message.startsWith('event=transfer_finished'))).toBe(
      true
    )

    const devbox = makeSession({ server: 'dev-box', cwd: '/home/demo/projects' })
    expect(activity.download(devbox.session, [makeEntry('notes.txt')])).toBe('')
    const devJob = activity.jobs[activity.jobs.length - 1]
    expect(devJob.server).toBe('dev-box')
    expect(devJob.path).toBe('/home/demo/projects')
    expect(devJob.status).toBe('running')
  })

  it('validates uploads, creates files in the original session directory, and isolates sessions', () => {
    const activity = createActivity()
    const primary = makeSession({
      server: 'dev-box',
      cwd: '/home/demo/projects',
      existing: ['notes.txt'],
    })
    expect(activity.upload(primary.session, 'notes.txt', false)).toBe('已存在同名项目')
    expect(activity.upload(primary.session, 'report.pdf', false)).toBe('')
    expect(activity.jobs).toHaveLength(2)
    expect(activity.upload(primary.session, 'report.pdf', false)).toBe('已存在同名项目')
    expect(activity.upload(primary.session, 'assets', true)).toBe('')

    for (const bad of ['', '   ', '.', '..', 'a/b', 'a\\b']) {
      expect(activity.upload(primary.session, bad, false)).not.toBe('')
    }
    expect(activity.jobs).toHaveLength(3)

    const upload = activity.jobs[1]
    const folder = activity.jobs[2]
    expect(upload.status).toBe('running')
    expect(folder.status).toBe('waiting')
    expect(upload.dir).toBe('up')

    primary.stub.cwd = '/home/demo/transfer'
    const other = makeSession({ server: 'dev-box', cwd: '/home/demo/projects' })
    runUntil(activity, () => upload.status === 'done' && folder.status === 'done')
    expect(primary.created).toHaveLength(2)
    expect(primary.created[0]).toMatchObject({
      name: 'report.pdf',
      dir: false,
      path: '/home/demo/projects',
    })
    expect(primary.created[1]).toMatchObject({
      name: 'assets',
      dir: true,
      path: '/home/demo/projects',
    })
    expect(primary.stub.exists('report.pdf', '/home/demo/projects')).toBe(true)
    expect(primary.stub.exists('assets', '/home/demo/projects')).toBe(true)
    expect(other.created).toHaveLength(0)
    expect(primary.stub.exists('report.pdf', '/home/demo/transfer')).toBe(false)
  })

  it('supports pause, resume, cancel, and staggered queue handoff', () => {
    const activity = createActivity()
    const { session } = makeSession()
    activity.tick()
    const initial = findJob(activity, 1)
    const beforePause = initial.progress
    activity.toggle(1)
    expect(initial.status).toBe('paused')
    for (let i = 0; i < 4; i += 1) activity.tick()
    expect(initial.progress).toBe(beforePause)
    activity.toggle(1)
    expect(initial.status).toBe('running')
    activity.tick()
    expect(initial.progress).toBeGreaterThan(beforePause)

    expect(activity.download(session, [makeEntry('next.bin', false, 512 * 1024)])).toBe('')
    const queued = activity.jobs[1]
    expect(queued.status).toBe('waiting')
    activity.cancel(1)
    expect(activity.jobs.some((job) => job.id === 1)).toBe(false)
    expect(queued.status).toBe('running')
    activity.cancel(queued.id)
    expect(activity.jobs).toHaveLength(0)
    activity.cancel(999)
    activity.toggle(999)
  })

  it('marks failed uploads, retries them, and keeps the job remappable', () => {
    const activity = createActivity()
    const target = makeSession({ server: 'dev-box', cwd: '/home/demo/projects', failCreate: true })
    expect(activity.upload(target.session, 'archive.zip', false)).toBe('')
    const job = activity.jobs[1]
    runUntil(activity, () => job.status === 'failed')
    expect(job.progress).toBe(100)
    expect(job.error).toBe('模拟写入失败')
    expect(target.created).toHaveLength(1)
    expect(target.stub.exists('archive.zip')).toBe(false)
    activity.retry(job.id)
    expect(job.status).toBe('running')
    expect(job.progress).toBe(0)
    expect(job.error).toBeUndefined()

    target.setFailCreate(false)
    runUntil(activity, () => job.status === 'done')
    expect(target.created).toHaveLength(2)
    expect(target.stub.exists('archive.zip', '/home/demo/projects')).toBe(true)
    expect(job.progress).toBe(100)
    activity.retry(job.id)
    expect(job.status).toBe('done')
  })

  it('freezes transfers while offline and resumes after reconnect', () => {
    const activity = createActivity()
    const { session } = makeSession()
    expect(activity.download(session, [makeEntry('queued.txt')])).toBe('')
    const initial = findJob(activity, 1)
    const queued = activity.jobs[1]
    activity.tick()
    const before = initial.progress
    activity.disconnect('serve1')
    expect(activity.online('serve1')).toBe(false)
    expect(activity.download(session, [makeEntry('blocked.txt')])).not.toBe('')
    expect(activity.upload(session, 'blocked.txt', false)).not.toBe('')
    for (let i = 0; i < 5; i += 1) activity.tick()
    expect(initial.progress).toBe(before)
    expect(initial.status).toBe('running')
    expect(queued.status).toBe('waiting')
    expect(activity.logs.some((entry) => entry.message.startsWith('event=disconnected'))).toBe(
      true
    )

    activity.reconnect('serve1')
    expect(activity.online('serve1')).toBe(true)
    activity.tick()
    expect(initial.progress).toBeGreaterThan(before)
    runUntil(activity, () => queued.status === 'done')
    expect(activity.logs.some((entry) => entry.message.startsWith('event=connected'))).toBe(true)
  })

  it('keeps logs bounded and stamps new entries', () => {
    const activity = createActivity()
    for (let i = 0; i < 520; i += 1) {
      activity.log(`事件 ${i}`)
    }
    expect(activity.logs.length).toBeLessThanOrEqual(500)
    expect(activity.logs.length).toBe(500)
    const newest = activity.logs[activity.logs.length - 1]
    expect(newest.message).toBe('事件 519')
    expect(newest.time).toMatch(/^\d{2}:\d{2}:\d{2}$/)
    expect(activity.logs.every((entry) => /^\d{2}:\d{2}:\d{2}$/.test(entry.time))).toBe(true)
  })

  it('filters logs by module and severity and copies three-part rows', () => {
    const activity = createActivity()
    activity.log('旧中文事件')
    activity.log('event=transfer_retry task=3 attempt=1', 'transfer', 'warn')
    activity.log('event=exec_failed stage=start kind=spawn', 'exec', 'error')
    const entries = activity.logs
    expect(entries[entries.length - 1].module).toBe('exec')
    expect(entries[entries.length - 1].level).toBe('error')
    expect(filterLogs(entries, 'transfer', false).map((entry) => entry.module)).toEqual([
      'transfer',
      'transfer',
    ])
    const onlyErrors = filterLogs(entries, 'all', true)
    expect(onlyErrors.every((entry) => entry.level === 'warn' || entry.level === 'error')).toBe(
      true
    )
    expect(filterLogs(entries, 'transfer', true)).toHaveLength(1)
    expect(filterLogs(entries, 'files', false)).toHaveLength(1)
    expect(filterLogs(entries, 'app', false).some((entry) => entry.message === '旧中文事件')).toBe(
      true
    )
    expect(formatLogRows(filterLogs(entries, 'exec', false))).toEqual([
      `${entries[entries.length - 1].time} ERROR event=exec_failed stage=start kind=spawn`,
    ])
    expect(formatSpeed(1024)).toBe('1.0 KB/s')
    expect(formatSpeed(0)).toBe('—')
    expect(formatEta(16)).toBe('剩 16 秒')
    expect(formatEta(120)).toBe('剩 2 分')
    expect(formatEta(null)).toBe('—')
  })

  it('normalizes explicit-module non-event messages to escaped raw events only when needed', () => {
    const activity = createActivity()
    activity.log('开始检查更新', 'app')
    const normalized = activity.logs[activity.logs.length - 1]
    expect(normalized.module).toBe('app')
    expect(normalized.level).toBe('info')
    expect(normalized.message).toBe('event=log message=开始检查更新')

    activity.log('切换连接 · serve1', 'connection', 'warn')
    const warned = activity.logs[activity.logs.length - 1]
    expect(warned.module).toBe('connection')
    expect(warned.level).toBe('warn')
    expect(warned.message).toBe('event=log message="切换连接 · serve1"')

    activity.log('已复制 "A"\\B=1', 'app')
    expect(activity.logs[activity.logs.length - 1].message).toBe(
      'event=log message="已复制 \\"A\\"\\\\B=1"'
    )

    activity.log('event=connected host=serve1', 'connection')
    expect(activity.logs[activity.logs.length - 1].message).toBe(
      'event=connected host=serve1'
    )
    activity.log('旧中文消息保持原样')
    const legacy = activity.logs[activity.logs.length - 1]
    expect(legacy.module).toBe('app')
    expect(legacy.level).toBe('info')
    expect(legacy.message).toBe('旧中文消息保持原样')
  })

  it('tracks speed/eta and clears only finished jobs', () => {
    const activity = createActivity()
    const sample = activity.jobs[0]
    activity.tick()
    expect(sample.speed).toBeGreaterThan(0)
    expect(sample.eta).toBeGreaterThan(0)
    expect(formatSpeed(sample.speed)).toMatch(/MB\/s$/)
    expect(formatEta(sample.eta)).toMatch(/^剩 /)

    const dev = makeSession({ server: 'dev-box' })
    expect(activity.download(dev.session, [makeEntry('done.bin', false, 1024 * 1024)])).toBe('')
    const quick = activity.jobs[1]
    runUntil(activity, () => quick.status === 'done')
    expect(quick.speed).toBe(0)
    expect(quick.eta).toBeNull()

    activity.clearFinished('dev-box')
    expect(activity.jobs.some((job) => job.id === quick.id)).toBe(false)
    expect(activity.jobs.some((job) => job.id === 1)).toBe(true)
    runUntil(activity, () => sample.status === 'done')
    activity.clearFinished()
    expect(activity.jobs).toHaveLength(0)
    expect(activity.logs[activity.logs.length - 1].message).toMatch(
      /^event=transfer_cleared count=/
    )
  })

  it('resolves conflicts with skip, unique rename, and safe overwrite', () => {
    const activity = createActivity()
    const session = createSession('serve1')
    expect(session.create('dup.bin', false, 100)).toBe('')
    expect(session.create('dup-dir', true)).toBe('')
    expect(activity.upload(session, 'dup.bin', false)).toBe('已存在同名项目')

    expect(activity.resolveConflict(session, 'dup.bin', false, 'skip')).toBe('')
    expect(session.exists('dup.bin')).toBe(true)
    expect(session.rows.find((entry) => entry.name === 'dup.bin')?.size).toBe(100)

    expect(activity.resolveConflict(session, 'dup.bin', false, 'rename')).toBe('')
    expect(session.exists('dup (1).bin')).toBe(true)
    expect(session.rows.find((entry) => entry.name === 'dup (1).bin')?.size).toBe(
      uploadSize(false)
    )
    expect(activity.resolveConflict(session, 'dup.bin', false, 'rename')).toBe('')
    expect(session.exists('dup (2).bin')).toBe(true)

    expect(activity.resolveConflict(session, 'dup.bin', false, 'overwrite')).toBe('')
    expect(session.exists('dup.bin')).toBe(true)
    expect(session.rows.find((entry) => entry.name === 'dup.bin')?.size).toBe(uploadSize(false))
    expect(session.rows.find((entry) => entry.name === 'dup.bin')?.size).not.toBe(100)

    expect(activity.resolveConflict(session, 'dup-dir', false, 'overwrite')).not.toBe('')
    expect(session.exists('dup-dir')).toBe(true)
    expect(session.rows.find((entry) => entry.name === 'dup-dir')?.dir).toBe(true)
    expect(activity.resolveConflict(session, 'bad/name', false, 'skip')).not.toBe('')
    expect(activity.resolveConflict(session, 'x', false, 'bogus' as 'skip')).not.toBe('')
    expect(
      activity.logs.some(
        (entry) => entry.module === 'transfer' && entry.message.startsWith('event=transfer_conflict')
      )
    ).toBe(true)

    activity.disconnect('serve1')
    expect(activity.resolveConflict(session, 'dup.bin', false, 'skip')).not.toBe('')
  })

  it('tracks online state reactively in computed values', () => {
    const activity = createActivity()
    const online = computed(() => activity.online('serve1'))
    const offlineJobs = computed(
      () => activity.jobs.filter((job) => !activity.online(job.server)).length
    )
    expect(online.value).toBe(true)
    expect(offlineJobs.value).toBe(0)
    activity.disconnect('serve1')
    expect(online.value).toBe(false)
    expect(offlineJobs.value).toBe(1)
    activity.reconnect('serve1')
    expect(online.value).toBe(true)
    expect(offlineJobs.value).toBe(0)
  })

  it('slows only the initial sample download and keeps later transfers quick', () => {
    const activity = createActivity()
    const sample = activity.jobs[0]
    for (let i = 0; i < 31; i += 1) {
      activity.tick()
    }
    expect(sample.status).toBe('running')
    expect(sample.progress).toBe(99)
    activity.tick()
    expect(sample.progress).toBe(100)
    expect(sample.status).toBe('done')

    const fresh = createActivity()
    const dev = makeSession({ server: 'dev-box' })
    expect(fresh.download(dev.session, [makeEntry('quick.bin', false, 2 * 1024 * 1024)])).toBe('')
    const quick = fresh.jobs[1]
    let ticks = 0
    while (quick.status !== 'done' && ticks < 10) {
      fresh.tick()
      ticks += 1
    }
    expect(quick.status).toBe('done')
    expect(ticks).toBeLessThanOrEqual(5)
  })

  it('shows waiting for reconnect in both drawer and sidebar while offline', async () => {
    const activity = createActivity()
    const { session } = makeSession()
    expect(activity.download(session, [makeEntry('queued.txt')])).toBe('')
    activity.disconnect('serve1')

    const drawerOffline = await renderToString(
      createSSRApp(ActivityDrawer, { activity, panel: 'jobs' })
    )
    const sidebarOffline = await renderToString(createSSRApp(ActiveJob, { activity }))
    expect(drawerOffline.match(/等待重连/g)?.length ?? 0).toBeGreaterThanOrEqual(2)
    expect(drawerOffline).not.toContain('下载中')
    expect(sidebarOffline).toContain('等待重连')
    expect(sidebarOffline).not.toContain('正在下载')

    activity.reconnect('serve1')
    const drawerOnline = await renderToString(
      createSSRApp(ActivityDrawer, { activity, panel: 'jobs' })
    )
    const sidebarOnline = await renderToString(createSSRApp(ActiveJob, { activity }))
    expect(drawerOnline).toContain('下载中')
    expect(drawerOnline).toContain('排队等待')
    expect(drawerOnline).not.toContain('等待重连')
    expect(sidebarOnline).toContain('正在下载')
    expect(sidebarOnline).not.toContain('等待重连')
  })

  it('renders transfer columns and actions in the drawer', async () => {
    const activity = createActivity()
    const html = await renderToString(createSSRApp(ActivityDrawer, { activity, panel: 'jobs' }))
    for (const column of ['名称', '目标', '进度', '速度', '剩余时间', '状态', '操作']) {
      expect(html).toContain(column)
    }
    expect(html).toContain('全部清除')
    expect(html).toContain('暂停')
    expect(html).toContain('取消')
    expect(html).toContain('assets.tar.gz')
    expect(html).toContain('MB/s')
    expect(html).toMatch(/剩 \d+ 秒/)
  })

  it('renders log filters and three-part visible rows', async () => {
    const activity = createActivity()
    activity.log('event=exec_failed stage=start kind=spawn', 'exec', 'error')
    activity.log('event=transfer_retry task=3 attempt=1', 'transfer', 'warn')
    const html = await renderToString(createSSRApp(ActivityDrawer, { activity, panel: 'logs' }))
    expect(html).toContain('筛选日志')
    expect(html).toContain('funnel-icon')
    expect(html).toContain('aria-haspopup="menu"')
    expect(html).toContain('aria-expanded="false"')
    expect(html).not.toContain('<select')
    expect(html).not.toContain('module-select')
    expect(html).toContain('仅错误/警告')
    expect(html).toContain('复制可见日志')
    expect(LOG_MODULE_OPTIONS.map((option) => option.label)).toEqual([
      '全部',
      '连接',
      '文件',
      '传输',
      '命令',
      '应用',
    ])
    expect(html).toContain('INFO')
    expect(html).toContain('WARN')
    expect(html).toContain('ERROR')
    expect(html).toContain('event=exec_failed stage=start kind=spawn')
    expect(html).not.toContain('>模块<')
    const earliest = html.indexOf('event=connected host=serve1')
    const latest = html.indexOf('event=transfer_retry task=3 attempt=1')
    expect(earliest).toBeGreaterThanOrEqual(0)
    expect(latest).toBeGreaterThan(earliest)
  })

  it('filters jobs by server while keeping logs global', async () => {
    const activity = createActivity()
    const dev = makeSession({ server: 'dev-box', cwd: '/home/demo/projects' })
    expect(activity.upload(dev.session, 'new.txt', false)).toBe('')
    activity.log('event=connection_probe server=serve1', 'connection', 'info')

    const sidebarDev = await renderToString(createSSRApp(ActiveJob, { activity, server: 'dev-box' }))
    expect(sidebarDev).toContain('new.txt')
    expect(sidebarDev).not.toContain('assets.tar.gz')

    const drawerDev = await renderToString(
      createSSRApp(ActivityDrawer, { activity, panel: 'jobs', server: 'dev-box' })
    )
    expect(drawerDev).toContain('new.txt')
    expect(drawerDev).not.toContain('assets.tar.gz')

    const drawerServe = await renderToString(
      createSSRApp(ActivityDrawer, { activity, panel: 'jobs', server: 'serve1' })
    )
    expect(drawerServe).toContain('assets.tar.gz')
    expect(drawerServe).not.toContain('new.txt')

    const logsDev = await renderToString(
      createSSRApp(ActivityDrawer, { activity, panel: 'logs', server: 'dev-box' })
    )
    expect(logsDev).toContain('event=connection_probe server=serve1')
    expect(logsDev).toContain('event=transfer_queued')
  })

  it('renders conflict dialog metadata, options, and dangerous folder warning', async () => {
    const session = createSession('serve1')
    expect(session.create('dup.bin', false, 2048)).toBe('')
    expect(session.create('dup-dir', true)).toBe('')
    const html = await renderToString(
      createSSRApp(ConflictDialog, { session, name: 'dup.bin', dir: false })
    )
    expect(html).toContain('文件已存在')
    expect(html).toContain('dup.bin')
    expect(html).toContain(formatSize(2048))
    expect(html).toContain(formatSize(uploadSize(false)))
    expect(html).toContain('对之后所有冲突应用此选择')
    for (const label of ['取消', '跳过', '重命名', '覆盖']) {
      expect(html).toContain(label)
    }
    const folderHtml = await renderToString(
      createSSRApp(ConflictDialog, { session, name: 'dup-dir', dir: false })
    )
    expect(folderHtml).toContain('不能覆盖已存在的文件夹')
  })
})
