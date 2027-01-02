<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import ActiveJob from './components/ActiveJob.vue';
import ActivityDrawer from './components/ActivityDrawer.vue';
import ConflictDialog from './components/activity/ConflictDialog.vue';
import ConnectionsPage from './components/connections/ConnectionsPage.vue';
import Icon from './components/Icon.vue';
import SettingsPage from './components/settings/SettingsPage.vue';
import FailureState from './components/simulation/FailureState.vue';
import FileTable from './components/shell/FileTable.vue';
import InfoPanel from './components/shell/InfoPanel.vue';
import NavBar from './components/shell/NavBar.vue';
import ShellDialog from './components/shell/ShellDialog.vue';
import ShellMenu from './components/shell/ShellMenu.vue';
import SideBar from './components/shell/SideBar.vue';
import StatusBar from './components/shell/StatusBar.vue';
import TitleBar from './components/shell/TitleBar.vue';
import ToolBar from './components/shell/ToolBar.vue';
import { useTabs } from './composables/useTabs';
import { useTicker } from './composables/useTicker';
import { createSimulation } from './composables/useSimulation';
import type { ModalFailureKind } from './composables/useSimulation';
import { createToasts } from './composables/useToasts';
import type { ToastLevel } from './composables/useToasts';
import { consoleSuggestion, createActivity } from './model/activity';
import type { Activity, ConflictChoice, LogLevel, LogModule } from './model/activity';
import { HOME } from './model/files';
import type { Entry, InlineEditKind, Session, SortKey } from './model/files';
import { createSettings, fontSize } from './model/settings';
import type { Settings } from './model/settings';
import visual from '../../themes/rfm-visual.json';
import { assessClose, affectedJobs } from './shell/closeGuard';
import type { CloseAssessment, CloseCopy, CloseScope } from './shell/closeGuard';
import { buildDialog } from './shell/dialogs';
import type { DialogKind, DialogModel } from './shell/dialogs';
import { buildMenuItems } from './shell/menus';
import type { Density, MenuContext, MenuId, MenuItem } from './shell/menus';
import { isConsoleKeyword, joinPath, tildePath } from './shell/paths';
import { mapShellShortcut } from './shell/shortcuts';
import type { ShellShortcut } from './shell/shortcuts';
import './styles/shell.css';

interface PasteItem {
  name: string;
  dir: boolean;
}

interface DialogState {
  seq: number;
  kind: DialogKind;
  error: string;
  close: CloseCopy | null;
  context: string;
  pasteItems: PasteItem[];
}

interface CloseRequest {
  scope: CloseScope;
  server?: string;
  tabKey?: number;
}

interface ConflictState {
  session: Session;
  name: string;
  dir: boolean;
  queue: PasteItem[];
}

interface FileTableApi {
  focus(): void;
  scrollToName(name: string): void;
  scrollToTop(): void;
  startEdit?: (kind: InlineEditKind, initial: string) => void;
  cancelEdit?: () => void;
}

const VIRTUAL_CLIPBOARD: readonly PasteItem[] = [
  { name: '说明文档.txt', dir: false },
  { name: 'assets', dir: true },
];
const DEFAULT_FONT_SANS =
  '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", sans-serif';
const DEFAULT_FONT_MONO = 'Consolas, "Cascadia Mono", monospace';

const rootEl = ref<HTMLElement | null>(null);
const standbyPrimary = ref<HTMLButtonElement | null>(null);
const tableRef = ref<InstanceType<typeof FileTable> | null>(null);
const navRef = ref<InstanceType<typeof NavBar> | null>(null);

const activity = ref<Activity>(createActivity());
const settings = ref<Settings>(createSettings());
const settingsKey = ref(0);
const connectionsKey = ref(0);

const panel = ref<'jobs' | 'logs' | null>(null);
const drawerHeight = ref(210);
const infoOpen = ref(false);
const menu = ref<{ id: MenuId; x: number; y: number } | null>(null);
const appSize = reactive({ width: 0, height: 0 });
const dialog = ref<DialogState | null>(null);
const conflict = ref<ConflictState | null>(null);
const density = ref<Density>('');
const sideMode = ref<'' | 'fly'>('');
const searchExpanded = ref(false);
const editingPath = ref(false);
const pathDraft = ref('');
const suggestionDismissed = ref(false);
const windowState = ref<'normal' | 'minimized' | 'closed'>('normal');
const maximized = ref(false);

const sim = createSimulation();
const {
  items: toasts,
  push: pushToast,
  dismiss: dismissToast,
  clear: clearToasts,
} = createToasts();

let dialogSeq = 0;
let batchApplyAll: ConflictChoice | null = null;
let drawerDragStartY = 0;
let drawerDragStartH = 0;
let pendingClose: CloseRequest | null = null;
let pendingReconnectRetry: string | null = null;
let closedWasMaximized = false;

const {
  tabs,
  activeKey,
  activeTab: tab,
  activeSession: session,
  summaries: tabSummaries,
  select: selectTabKey,
  close: closeTabKey,
  connect: connectTab,
  openSettings: openSettingsTab,
  openConnections: openConnectionsTab,
  openConnectionsOnly: collapseTabsToConnections,
  move: moveTabKey,
  reset: resetTabs,
} = useTabs(() => activity.value);

const activeSession = computed<Session | null>(() => session.value);
const isFileTab = computed(() => tab.value.kind === 'file' && activeSession.value !== null);
const online = computed(() => {
  const s = activeSession.value;
  return s ? activity.value.online(s.server) : true;
});
const searchingTree = computed(() => activeSession.value?.searchingTree === true);
const tabPinned = computed(() => {
  const s = activeSession.value;
  return s ? s.pins.includes(s.cwd) : false;
});
const selectedEntries = computed<Entry[]>(() => {
  const s = activeSession.value;
  if (!s) return [];
  return s.rows.filter((entry) => s.selected.includes(entry.name));
});
const selectedSize = computed(() =>
  selectedEntries.value.reduce((total, entry) => total + (entry.dir ? 0 : entry.size), 0),
);
const searchActive = computed(
  () => searchExpanded.value || (activeSession.value?.query ?? '') !== '',
);
const unfinishedJobs = computed(() =>
  activity.value.jobs.filter((job) => job.status !== 'done'),
);
const unfinishedCount = computed(() => unfinishedJobs.value.length);
const jobSummary = computed(() => {
  const list = unfinishedJobs.value;
  const first = list.find((job) => job.status === 'running') ?? list[0];
  if (!first) return '';
  const running = list.filter((job) => job.status === 'running').length;
  const state = running > 0 ? `${running} 个进行中` : first.status === 'paused' ? '已暂停' : '排队中';
  const name = first.name.length > 14 ? first.name.slice(0, 12) + '…' : first.name;
  return `${state} · ${name} ${Math.floor(first.progress)}%`;
});
const openFileServers = computed(() =>
  tabs.value.filter((item) => item.kind === 'file' && item.session).map((item) => item.server),
);
const permissionActive = computed(
  () => isFileTab.value && sim.state.permission?.tabKey === tab.value.key,
);
const reconnectActive = computed(
  () =>
    isFileTab.value &&
    sim.state.reconnect !== null &&
    activeSession.value?.server === sim.state.reconnect.server,
);
const modalFailure = computed<ModalFailureKind | null>(() => sim.state.modal);
const fileOpsBlocked = computed(
  () => !online.value || searchingTree.value || permissionActive.value || reconnectActive.value,
);
function rowHeight(value: Density): number {
  if (value === 'dense') return visual.row_heights[0];
  if (value === 'air') return visual.row_heights[2];
  return visual.row_heights[1];
}

const rootStyle = computed<Record<string, string>>(() => {
  const uiFont = settings.value.uiFont.trim();
  const monoFont = settings.value.monoFont.trim();
  return {
    '--rfm-s': `${fontSize(settings.value.fontLevel)}px`,
    '--rfm-row': `${rowHeight(density.value)}px`,
    '--rfm-font-sans': uiFont ? `"${uiFont}", ${DEFAULT_FONT_SANS}` : DEFAULT_FONT_SANS,
    '--rfm-mono': monoFont ? `"${monoFont}", ${DEFAULT_FONT_MONO}` : DEFAULT_FONT_MONO,
    '--rfm-drawer-h': `${drawerHeight.value}px`,
  };
});
const editSuggestion = computed(() => {
  if (!editingPath.value || suggestionDismissed.value) return '';
  return consoleSuggestion(pathDraft.value);
});
const dialogModel = computed<DialogModel | null>(() => {
  const current = dialog.value;
  if (!current) return null;
  const s = activeSession.value;
  return buildDialog({
    kind: current.kind,
    server: s?.server ?? '',
    cwd: s?.cwd ?? '/',
    home: HOME,
    names: s ? [...s.selected] : [],
    close: current.close ?? undefined,
    context: current.context !== '' ? current.context : undefined,
    existingTerminals:
      current.kind === 'console' && s ? sim.terminalCount(s.server) : 0,
    pasteItems: current.pasteItems,
  });
});

function menuContext(): MenuContext {
  const s = activeSession.value;
  const selectedRows = s ? s.rows.filter((entry) => s.selected.includes(entry.name)) : [];
  const first = selectedRows[0];
  const selectedDirName =
    s && s.selected.length === 1 && first && first.dir ? first.name : null;
  return {
    selectedCount: s?.selected.length ?? 0,
    selectedDirName,
    cwd: s?.cwd ?? '/',
    pins: s?.pins ?? [],
    density: density.value,
    hidden: settings.value.hidden,
    info: infoOpen.value,
    online: online.value,
    searchingTree: searchingTree.value,
    server: s?.server ?? '',
    fileTab: isFileTab.value,
    permissionActive: permissionActive.value,
    reconnectActive: reconnectActive.value,
  };
}

const menuItems = computed<MenuItem[]>(() => {
  const current = menu.value;
  if (!current) return [];
  return buildMenuItems(current.id, menuContext());
});

useTicker(
  () => activity.value,
  () => dialog.value !== null || windowState.value !== 'normal' || sim.state.modal !== null,
);

function syncHidden(hidden: boolean): void {
  for (const item of tabs.value) {
    const s = item.session;
    if (s && s.hidden !== hidden) s.toggleHidden();
  }
}

watch(
  () => settings.value.hidden,
  (hidden) => syncHidden(hidden),
);

function notify(text: string, module?: LogModule, level: LogLevel = 'info'): void {
  const toastLevel: ToastLevel =
    level === 'error' ? 'error' : level === 'warn' ? 'warning' : module !== undefined ? 'success' : 'info';
  pushToast(text, toastLevel);
  if (module) activity.value.log(text, module, level);
}

function toastIcon(level: ToastLevel): string {
  if (level === 'success') return 'check';
  if (level === 'error') return 'close';
  return 'info';
}

function requireOnline(): boolean {
  if (online.value) return true;
  notify('当前连接已断开，请先重新连接', 'connection', 'warn');
  return false;
}

function requireWritable(): boolean {
  const s = activeSession.value;
  if (!s) return false;
  if (permissionActive.value) {
    notify('请先处理当前目录错误', 'files', 'warn');
    return false;
  }
  if (s.searchingTree) {
    notify('跨目录搜索结果仅支持定位，请先清空搜索再操作', 'files', 'warn');
    return false;
  }
  if (!requireOnline()) return false;
  return true;
}

function focusApp(): void {
  rootEl.value?.focus({ preventScroll: true });
}

function focusTable(): void {
  tableRef.value?.focus();
}

function tableApi(): FileTableApi | null {
  return tableRef.value as FileTableApi | null;
}

// ---- 标签 ------------------------------------------------------------------

function afterTabChange(): void {
  panel.value = null;
  infoOpen.value = false;
  menu.value = null;
  dialog.value = null;
  pendingClose = null;
  conflict.value = null;
  editingPath.value = false;
  pathDraft.value = '';
  suggestionDismissed.value = false;
  searchExpanded.value = false;
  if (sideMode.value === 'fly') sideMode.value = '';
  nextTick(() => {
    tableApi()?.scrollToTop();
    focusApp();
  });
}

function selectTab(key: number): void {
  if (selectTabKey(key)) afterTabChange();
}

function closeTabDirect(key: number): void {
  const item = tabs.value.find((entry) => entry.key === key);
  if (item?.kind === 'file' && item.session) {
    sim.clearPermissionForTab(key);
    if (sim.state.reconnect?.server === item.server) sim.clearReconnect(item.server);
  }
  const before = activeKey.value;
  if (!closeTabKey(key)) return;
  if (activeKey.value !== before) afterTabChange();
}

function requestTabClose(key: number): void {
  const item = tabs.value.find((entry) => entry.key === key);
  if (!item) return;
  if (tabs.value.length <= 1) {
    // 末个连接/设置标签禁止关闭，避免把唯一的非文件页面关掉；
    // 仅剩单个文件标签时沿用关闭最后一个标签即关闭窗口的约定。
    if (item.kind === 'file') requestCloseWindow();
    else notify('至少保留一个标签页', 'app', 'warn');
    return;
  }
  if (item.kind !== 'file' || !item.session) {
    closeTabDirect(key);
    return;
  }
  const scope: CloseScope = { intent: 'tab', server: item.server, tabTitle: item.server };
  const assessment = assessFor(scope);
  if (!assessment.needed) {
    closeTabDirect(key);
    return;
  }
  openCloseConfirm({ scope, server: item.server, tabKey: key }, assessment);
}

function closeActiveTab(): void {
  requestTabClose(tab.value.key);
}

function switchToOtherFileTab(): void {
  const fileTabs = tabs.value.filter((item) => item.kind === 'file');
  if (fileTabs.length <= 1) {
    openConnections();
    return;
  }
  const index = fileTabs.findIndex((item) => item.key === activeKey.value);
  const next = fileTabs[(index + 1) % fileTabs.length];
  if (next) selectTab(next.key);
}

function connectServer(server: string): void {
  const name = typeof server === 'string' ? server.trim() : '';
  if (name === '') return;
  if (connectTab(name)) {
    syncHidden(settings.value.hidden);
    activity.value.log('切换连接 · ' + name, 'connection');
    afterTabChange();
  }
}

function openSettings(): void {
  if (openSettingsTab()) afterTabChange();
}

function openConnections(): void {
  if (openConnectionsTab()) afterTabChange();
}

function moveTab(fromKey: number, toKey: number): void {
  moveTabKey(fromKey, toKey);
}

function toggleSide(): void {
  if (!window.matchMedia('(max-width: 712px)').matches) return;
  sideMode.value = sideMode.value === 'fly' ? '' : 'fly';
}

function closeSide(): void {
  sideMode.value = '';
}

// ---- 窗口控制与关闭保护 ----------------------------------------------------

/** 进入待机（最小化/关闭）前清掉会悬浮在外的瞬态弹层；页面状态本身保留在挂载的 DOM 中。 */
function prepareStandby(): void {
  menu.value = null;
  // 关闭抽屉：同时移除其 Teleport 到 body 的日志筛选菜单与预览层。
  panel.value = null;
  editingPath.value = false;
  pathDraft.value = '';
  suggestionDismissed.value = false;
  sideMode.value = '';
}

function focusStandby(): void {
  nextTick(() => standbyPrimary.value?.focus({ preventScroll: true }));
}

function minimizeWindow(): void {
  if (dialog.value || conflict.value || sim.state.modal) return;
  prepareStandby();
  windowState.value = 'minimized';
  focusStandby();
}

function restoreWindow(): void {
  windowState.value = 'normal';
  nextTick(() => focusApp());
}

function toggleMaximize(): void {
  maximized.value = !maximized.value;
}

function assessFor(scope: CloseScope): CloseAssessment {
  const terminals =
    scope.intent === 'window'
      ? sim.totalTerminals()
      : scope.server
        ? sim.terminalCount(scope.server)
        : 0;
  return assessClose(scope, activity.value.jobs, terminals);
}

/** 按关闭请求的目标标签/服务器解析确认框顶部上下文；整个应用关闭不显示当前标签路径。 */
function closeContextFor(request: CloseRequest): string {
  const scope = request.scope;
  if (scope.intent === 'window') return '全部标签页 · 关闭整个应用';
  if (scope.intent === 'tab') {
    const target =
      tabs.value.find((item) => item.key === request.tabKey) ??
      tabs.value.find((item) => item.kind === 'file' && item.server === request.server);
    const server = target?.server ?? request.server ?? '';
    const cwd = target?.session?.cwd ?? '/';
    return `${server} · ${cwd}`;
  }
  const target = tabs.value.find(
    (item) => item.kind === 'file' && item.server === request.server,
  );
  const active = activeSession.value;
  const cwd =
    target?.session?.cwd ?? (active && active.server === request.server ? active.cwd : '/');
  return `${request.server ?? ''} · ${cwd}`;
}

function openCloseConfirm(request: CloseRequest, assessment: CloseAssessment): void {
  pendingClose = request;
  menu.value = null;
  dialogSeq += 1;
  dialog.value = {
    seq: dialogSeq,
    kind: 'closeConfirm',
    error: '',
    close: {
      intent: assessment.intent,
      title: assessment.title,
      body: assessment.body,
      note: assessment.note,
      confirmLabel: assessment.confirmLabel,
    },
    context: closeContextFor(request),
    pasteItems: [],
  };
}

function terminateScope(scope: CloseScope): void {
  const active = affectedJobs(activity.value.jobs, scope);
  for (const job of active) activity.value.cancel(job.id);
  if (scope.intent === 'window') sim.endTerminals();
  else if (scope.server) sim.endTerminals(scope.server);
}

function performActiveDisconnect(server: string): void {
  terminateScope({ intent: 'disconnect', server });
  sim.clearReconnect(server);
  sim.clearPermissionForServer(server);
  pendingReconnectRetry = null;
  activity.value.disconnect(server);
  notify('已断开连接 · ' + server);
}

function requestDisconnect(server: string): void {
  if (!server) return;
  const scope: CloseScope = { intent: 'disconnect', server };
  const assessment = assessFor(scope);
  if (!assessment.needed) {
    performActiveDisconnect(server);
    return;
  }
  openCloseConfirm({ scope, server }, assessment);
}

function requestActiveDisconnect(): void {
  const s = activeSession.value;
  if (s) requestDisconnect(s.server);
}

function performCloseWindow(): void {
  pendingClose = null;
  terminateScope({ intent: 'window' });
  sim.clearReconnect();
  sim.clearPermission();
  pendingReconnectRetry = null;
  closedWasMaximized = maximized.value;
  dialog.value = null;
  conflict.value = null;
  infoOpen.value = false;
  searchExpanded.value = false;
  prepareStandby();
  clearToasts();
  windowState.value = 'closed';
  focusStandby();
}

function requestCloseWindow(): void {
  if (conflict.value || sim.state.modal) return;
  if (dialog.value?.kind === 'closeConfirm') return;
  const scope: CloseScope = { intent: 'window' };
  const assessment = assessFor(scope);
  if (!assessment.needed) {
    performCloseWindow();
    return;
  }
  openCloseConfirm({ scope }, assessment);
}

function confirmCloseRequest(request: CloseRequest): void {
  const scope = request.scope;
  pendingClose = null;
  if (scope.intent === 'tab') {
    if (request.tabKey !== undefined) {
      terminateScope({ intent: 'tab', server: request.server });
      closeTabDirect(request.tabKey);
    }
  } else if (scope.intent === 'disconnect') {
    if (request.server) performActiveDisconnect(request.server);
  } else {
    performCloseWindow();
  }
  flushPendingReconnect();
}

function reopenFromClosed(): void {
  const rememberTabs = settings.value.rememberTabs;
  const rememberWindow = settings.value.rememberWindow;
  pendingClose = null;
  pendingReconnectRetry = null;
  dialog.value = null;
  conflict.value = null;
  infoOpen.value = false;
  searchExpanded.value = false;
  prepareStandby();
  sim.reset();
  if (!rememberTabs) {
    // 不记住标签页：不重建 activity、不重新挂载设置/连接页、不注入示例会话；
    // 仅收敛为单个连接标签，已保存的模拟连接与设置页分区保持不变。
    collapseTabsToConnections();
    batchApplyAll = null;
  }
  maximized.value = rememberWindow ? closedWasMaximized : false;
  windowState.value = 'normal';
  notify('窗口已重新打开（模拟）', 'app');
  nextTick(() => {
    tableApi()?.scrollToTop();
    focusApp();
  });
}

function onStandbyPrimary(): void {
  if (windowState.value === 'minimized') restoreWindow();
  else reopenFromClosed();
}

// ---- 重置 ------------------------------------------------------------------

function resetDemo(): void {
  activity.value = createActivity();
  settings.value = createSettings();
  settingsKey.value += 1;
  connectionsKey.value += 1;
  resetTabs();
  sim.reset();
  batchApplyAll = null;
  pendingClose = null;
  pendingReconnectRetry = null;
  closedWasMaximized = false;
  panel.value = null;
  drawerHeight.value = 210;
  infoOpen.value = false;
  menu.value = null;
  dialog.value = null;
  conflict.value = null;
  density.value = '';
  sideMode.value = '';
  searchExpanded.value = false;
  editingPath.value = false;
  pathDraft.value = '';
  suggestionDismissed.value = false;
  windowState.value = 'normal';
  maximized.value = false;
  clearToasts();
  notify('已重置演示', 'app');
  nextTick(() => {
    tableApi()?.scrollToTop();
    focusApp();
  });
}

// ---- 菜单 ------------------------------------------------------------------

function openMenuAt(id: MenuId, x: number, y: number): void {
  const root = rootEl.value;
  if (root) {
    appSize.width = root.clientWidth;
    appSize.height = root.clientHeight;
  }
  menu.value = { id, x, y };
}

function menuFromEvent(id: MenuId, event: MouseEvent): void {
  if (menu.value?.id === id) {
    menu.value = null;
    return;
  }
  const root = rootEl.value;
  if (!root) return;
  const rect = root.getBoundingClientRect();
  const target = event.target instanceof Element ? event.target : null;
  const trigger =
    target?.closest<HTMLElement>(`[data-menu-trigger="${id}"]`) ??
    root.querySelector<HTMLElement>(`[data-menu-trigger="${id}"]`);
  if (trigger) {
    const triggerRect = trigger.getBoundingClientRect();
    openMenuAt(id, triggerRect.left - rect.left, triggerRect.bottom - rect.top + 4);
  } else {
    openMenuAt(id, event.clientX - rect.left, event.clientY - rect.top);
  }
}

function onMenuSelect(item: MenuItem): void {
  if (item.kind !== 'item' || item.disabled) return;
  menu.value = null;
  const value = item.value ?? '';
  switch (item.action) {
    case 'mkdir':
      startInlineEdit('mkdir', '新建文件夹');
      return;
    case 'touch':
      startInlineEdit('touch', 'untitled.txt');
      return;
    case 'rename':
      startRename();
      return;
    case 'delete':
      openDialog('delete');
      return;
    case 'copy':
      openDialog('copy');
      return;
    case 'upFile':
      openDialog('upFile');
      return;
    case 'upFolder':
      openDialog('upFolder');
      return;
    case 'paste':
      openDialog('paste');
      return;
    case 'density':
      if (value === '' || value === 'dense' || value === 'air') density.value = value;
      return;
    case 'hidden':
      toggleHidden();
      return;
    case 'detail':
      infoOpen.value = !infoOpen.value;
      return;
    case 'info':
      infoOpen.value = true;
      return;
    case 'reset':
      resetDemo();
      return;
    case 'pin':
      togglePin(value === '' ? undefined : value);
      return;
    case 'open':
      openSelected();
      return;
    case 'download':
      downloadSelected();
      return;
    case 'all':
      if (requireOnline() && activeSession.value) {
        activeSession.value.selectAll();
        nextTick(focusTable);
      }
      return;
    case 'refresh':
      refresh();
      return;
    case 'disconnect':
      simulateDisconnect();
      return;
    case 'reconnect':
      reconnect();
      return;
    case 'conflict':
      simulateConflict();
      return;
    case 'sim-permission':
      toggleSimulationPermission();
      return;
    case 'sim-reconnect':
      startSimulationReconnect();
      return;
    case 'sim-recovery':
      openSimulationModal('recovery');
      return;
    case 'sim-crash':
      openSimulationModal('crash');
      return;
    default:
      return;
  }
}

function moveMenuFocus(direction: 1 | -1): void {
  const items = Array.from(
    rootEl.value?.querySelectorAll<HTMLElement>('.shell-menu .menu-item:not(:disabled)') ?? [],
  );
  if (items.length === 0) return;
  const active = document.activeElement;
  const index = items.indexOf(active instanceof HTMLElement ? active : items[0]!);
  const next = Math.min(items.length - 1, Math.max(0, index + direction));
  items[next]?.focus();
}

// ---- 对话框 / 遮罩 ---------------------------------------------------------

function openDialog(kind: 'delete' | 'copy' | 'upFile' | 'upFolder' | 'console' | 'paste'): void {
  const s = activeSession.value;
  if (!s) return;
  if (permissionActive.value) {
    notify('请先处理当前目录错误', 'files', 'warn');
    return;
  }
  if (kind === 'console') {
    if (!requireOnline()) return;
    activity.value.log(
      `打开远程控制台预览 · ${s.server} ${tildePath(s.cwd)}`,
      'exec',
    );
  } else if (kind === 'copy') {
    if (s.searchingTree) {
      notify('跨目录搜索结果仅支持定位，请先清空搜索再操作', 'files', 'warn');
      return;
    }
    if (s.selected.length === 0) {
      notify('请先选择项目', 'files', 'warn');
      return;
    }
  } else if (kind === 'delete') {
    if (!requireWritable()) return;
    if (s.selected.length === 0) {
      notify('请先选择项目', 'files', 'warn');
      return;
    }
  } else if (!requireWritable()) {
    return;
  }
  menu.value = null;
  dialogSeq += 1;
  dialog.value = {
    seq: dialogSeq,
    kind,
    error: '',
    close: null,
    context: '',
    pasteItems: kind === 'paste' ? VIRTUAL_CLIPBOARD.map((item) => ({ ...item })) : [],
  };
}

function closeDialog(focus: 'app' | 'table' = 'app'): void {
  if (!dialog.value) return;
  if (dialog.value.kind === 'closeConfirm') pendingClose = null;
  dialog.value = null;
  nextTick(() => {
    if (focus === 'table') focusTable();
    else focusApp();
    flushPendingReconnect();
  });
}

function completeNameChange(name: string, message: string): void {
  const s = activeSession.value;
  if (!s) return;
  if (name.startsWith('.')) {
    if (!s.hidden) s.toggleHidden();
    if (!settings.value.hidden) settings.value.hidden = true;
  }
  if (s.query) s.filter('');
  if (s.exists(name)) s.pick(name);
  tableApi()?.cancelEdit?.();
  notify(message, 'files');
  nextTick(() => {
    tableApi()?.scrollToName(name);
    focusTable();
  });
}

function confirmDialog(value: string, options: Record<string, boolean> = {}): void {
  const current = dialog.value;
  if (!current) return;
  const s = activeSession.value;
  switch (current.kind) {
    case 'console': {
      if (s) {
        const existing = sim.terminalCount(s.server);
        if (existing > 0 && options.endExisting === true) {
          sim.endTerminals(s.server);
          notify(`已结束 ${existing} 个模拟终端`, 'exec');
        }
        if (options.keepRunning === true) {
          sim.addTerminal(s.server, 1);
          activity.value.log(
            `保留模拟终端 · ${s.server} ${tildePath(s.cwd)}（${sim.terminalCount(s.server)} 个运行中）`,
            'exec',
          );
          notify('已保留模拟终端到当前会话', 'exec');
        }
      }
      closeDialog('app');
      return;
    }
    case 'copy':
      closeDialog('app');
      return;
    case 'closeConfirm': {
      const request = pendingClose;
      dialog.value = null;
      pendingClose = null;
      if (request) confirmCloseRequest(request);
      else nextTick(focusApp);
      return;
    }
    case 'delete': {
      if (!s) return;
      const names = [...s.selected];
      if (names.length === 0) {
        current.error = '请先选择项目';
        return;
      }
      const error = s.remove(names);
      if (error) {
        current.error = error;
        return;
      }
      dialog.value = null;
      notify(`已删除 ${names.length} 个项目`, 'files');
      nextTick(focusTable);
      return;
    }
    case 'upFile':
    case 'upFolder': {
      if (!s) return;
      submitUpload(s, value, current.kind === 'upFolder', true);
      return;
    }
    case 'paste': {
      if (!s) return;
      const queue = current.pasteItems.map((item) => ({ ...item }));
      dialog.value = null;
      processUploadQueue(s, queue, true);
      nextTick(focusApp);
      return;
    }
  }
}

function submitUpload(s: Session, name: string, dir: boolean, fromDialog: boolean): void {
  if (s.exists(name)) {
    dialog.value = null;
    conflict.value = { session: s, name, dir, queue: [] };
    return;
  }
  const error = activity.value.upload(s, name, dir);
  if (error) {
    if (fromDialog && dialog.value) dialog.value.error = error;
    else notify(error, 'files', 'error');
    return;
  }
  dialog.value = null;
  notify('已加入上传队列');
  panel.value = 'jobs';
  nextTick(focusApp);
}

function processUploadQueue(s: Session, queue: PasteItem[], openJobs: boolean): void {
  let queued = 0;
  while (queue.length > 0) {
    const item = queue[0];
    if (!item) break;
    if (s.exists(item.name)) {
      if (batchApplyAll) {
        queue.shift();
        const error = activity.value.resolveConflict(s, item.name, item.dir, batchApplyAll);
        if (error) notify(error, 'files', 'error');
        else queued += 1;
        continue;
      }
      queue.shift();
      conflict.value = { session: s, name: item.name, dir: item.dir, queue };
      return;
    }
    queue.shift();
    const error = activity.value.upload(s, item.name, item.dir);
    if (error) notify(error, 'files', 'error');
    else queued += 1;
  }
  if (openJobs && queued > 0) panel.value = 'jobs';
}

function onConflictResolve(choice: ConflictChoice, applyAll: boolean): void {
  const current = conflict.value;
  if (!current) return;
  const error = activity.value.resolveConflict(current.session, current.name, current.dir, choice);
  if (error) {
    notify(error, 'files', 'error');
    return;
  }
  conflict.value = null;
  if (applyAll) batchApplyAll = choice;
  panel.value = 'jobs';
  const label =
    choice === 'skip' ? '已跳过同名项目' : choice === 'rename' ? '已重命名并加入队列' : '已覆盖同名项目';
  notify(label);
  if (current.queue.length > 0) {
    processUploadQueue(current.session, current.queue, true);
  } else {
    nextTick(focusApp);
  }
}

function onConflictCancel(): void {
  conflict.value = null;
  nextTick(focusApp);
}

// ---- 导航与路径 ------------------------------------------------------------

function onMoved(): void {
  const s = activeSession.value;
  if (!s) return;
  panel.value = null;
  menu.value = null;
  editingPath.value = false;
  suggestionDismissed.value = false;
  if (sideMode.value === 'fly') sideMode.value = '';
  activity.value.log('打开 ' + s.cwd, 'files');
  nextTick(() => {
    tableApi()?.scrollToTop();
    focusApp();
  });
}

function navigate(kind: 'back' | 'forward' | 'up' | 'go', path = ''): void {
  if (!requireOnline()) return;
  if (permissionActive.value) {
    notify('请先处理当前目录错误', 'files', 'warn');
    return;
  }
  const s = activeSession.value;
  if (!s) return;
  const error =
    kind === 'back' ? s.back() : kind === 'forward' ? s.forward() : kind === 'up' ? s.up() : s.go(path);
  if (error) {
    notify(error, 'files', 'error');
    return;
  }
  onMoved();
}

function onSideGo(path: string): void {
  closeSide();
  navigate('go', path);
}

function startEdit(): void {
  if (editingPath.value) return;
  const s = activeSession.value;
  if (!s) return;
  if (permissionActive.value) {
    notify('请先处理当前目录错误', 'files', 'warn');
    return;
  }
  if (!requireOnline()) return;
  editingPath.value = true;
  pathDraft.value = s.cwd;
  suggestionDismissed.value = false;
  menu.value = null;
  nextTick(() => navRef.value?.focusEdit(true));
}

function onPathEditCanceled(): void {
  editingPath.value = false;
  pathDraft.value = '';
  suggestionDismissed.value = false;
  focusApp();
}

function onEditInput(value: string): void {
  pathDraft.value = value;
  suggestionDismissed.value = false;
}

function onEditEnter(value: string): void {
  if (!editingPath.value) return;
  const suggestion = editSuggestion.value;
  const executeConsole = suggestion !== '' || isConsoleKeyword(value);
  editingPath.value = false;
  suggestionDismissed.value = false;
  if (executeConsole) {
    openDialog('console');
    return;
  }
  navigate('go', value);
  nextTick(focusApp);
}

function onComplete(value: string): void {
  pathDraft.value = value;
  suggestionDismissed.value = true;
  nextTick(() => navRef.value?.focusEdit(false));
}

// ---- 搜索与排序 ------------------------------------------------------------

function onFilter(value: string): void {
  activeSession.value?.filter(value);
}

function onRecursive(value: boolean): void {
  const s = activeSession.value;
  if (!s) return;
  s.setRecursive(value);
  nextTick(() => tableApi()?.scrollToTop());
}

function activateSearch(): void {
  searchExpanded.value = true;
  nextTick(() => navRef.value?.focusSearch());
}

function clearSearch(): void {
  const s = activeSession.value;
  if (!s) return;
  s.filter('');
  s.clear();
  searchExpanded.value = false;
  focusApp();
}

function onSearchEnter(): void {
  const s = activeSession.value;
  if (!s) return;
  const first = s.rows[0];
  if (!first) return;
  s.pick(first.name);
  nextTick(() => {
    tableApi()?.scrollToName(first.name);
    focusTable();
  });
}

function onSort(key: SortKey): void {
  activeSession.value?.order(key);
  nextTick(() => tableApi()?.scrollToTop());
}

function toggleHidden(): void {
  settings.value.hidden = !settings.value.hidden;
  nextTick(() => tableApi()?.scrollToTop());
}

function refresh(): void {
  if (!requireOnline()) return;
  notify('已刷新当前目录', 'files');
}

// ---- 选择与打开 ------------------------------------------------------------

function onRowClick(name: string, event: MouseEvent): void {
  if (!requireOnline()) return;
  activeSession.value?.pick(name, event.ctrlKey, event.shiftKey);
  nextTick(focusTable);
}

function onRowContext(name: string, event: MouseEvent): void {
  if (!requireOnline()) return;
  const s = activeSession.value;
  if (!s) return;
  if (!s.selected.includes(name)) s.pick(name);
  const root = rootEl.value;
  if (!root) return;
  const rect = root.getBoundingClientRect();
  openMenuAt('context', event.clientX - rect.left, event.clientY - rect.top);
}

function onBlankContext(event: MouseEvent): void {
  if (!requireOnline()) return;
  const root = rootEl.value;
  if (!root) return;
  const rect = root.getBoundingClientRect();
  openMenuAt('blank', event.clientX - rect.left, event.clientY - rect.top);
}

function openSelected(name?: string): void {
  if (!requireOnline()) return;
  const s = activeSession.value;
  if (!s) return;
  const rows = s.rows;
  let entry: Entry | undefined;
  if (name !== undefined) entry = rows.find((item) => item.name === name);
  else entry = rows.find((item) => s.selected.includes(item.name));
  if (!entry) {
    notify('请先选择要打开的项目', 'files', 'warn');
    return;
  }
  if (s.searchingTree) {
    const error = s.locate(entry.name);
    if (error) {
      notify(error, 'files', 'error');
      return;
    }
    if (s.hidden !== settings.value.hidden) settings.value.hidden = s.hidden;
    const base = entry.name.split('/').pop() ?? entry.name;
    nextTick(() => {
      tableApi()?.scrollToName(base);
      focusTable();
    });
    return;
  }
  if (entry.dir) {
    const error = s.go(joinPath(s.cwd, entry.name));
    if (error) notify(error, 'files', 'error');
    else onMoved();
    return;
  }
  infoOpen.value = true;
}

function moveSelection(direction: 1 | -1): void {
  if (!requireOnline()) return;
  const s = activeSession.value;
  if (!s) return;
  const rows = s.rows;
  const count = rows.length;
  if (count === 0) return;
  let current = -1;
  for (let i = 0; i < count; i++) {
    const row = rows[i];
    if (row && s.selected.includes(row.name)) current = i;
  }
  let target: number;
  if (current < 0) target = direction === 1 ? 0 : count - 1;
  else target = Math.min(count - 1, Math.max(0, current + direction));
  const row = rows[target];
  if (!row) return;
  s.pick(row.name);
  nextTick(() => {
    tableApi()?.scrollToName(row.name);
    focusTable();
  });
}

// ---- 行内新建 / 重命名 -----------------------------------------------------

function startInlineEdit(kind: InlineEditKind, initial: string): void {
  if (!requireWritable()) return;
  menu.value = null;
  dialog.value = null;
  tableApi()?.startEdit?.(kind, initial);
}

function startRename(): void {
  const s = activeSession.value;
  if (!s) return;
  if (!requireWritable()) return;
  if (s.selected.length !== 1) {
    notify('请先选择项目', 'files', 'warn');
    return;
  }
  startInlineEdit('rename', s.selected[0] ?? '');
}

function onCommitEdit(kind: InlineEditKind, name: string): void {
  const s = activeSession.value;
  if (!s) return;
  if (!requireWritable()) {
    tableApi()?.cancelEdit?.();
    return;
  }
  let error = '';
  let message = '';
  if (kind === 'mkdir') {
    error = s.create(name, true);
    message = `已新建文件夹「${name}」`;
  } else if (kind === 'touch') {
    error = s.create(name, false, 0);
    message = `已新建文件「${name}」`;
  } else {
    const oldName = s.selected[0];
    if (s.selected.length !== 1 || oldName === undefined) {
      notify('请先选择项目', 'files', 'warn');
      tableApi()?.cancelEdit?.();
      return;
    }
    error = s.rename(oldName, name);
    message = `已重命名为「${name}」`;
  }
  if (error) {
    notify(error, 'files', 'error');
    return;
  }
  completeNameChange(name, message);
}

// ---- 快捷操作 --------------------------------------------------------------

function downloadSelected(): void {
  if (!requireWritable()) return;
  const s = activeSession.value;
  if (!s) return;
  const entries = s.rows.filter((entry) => s.selected.includes(entry.name));
  if (entries.length === 0) {
    notify('请先选择项目', 'files', 'warn');
    return;
  }
  const error = activity.value.download(s, entries);
  if (error) {
    notify(error, 'files', 'error');
    return;
  }
  notify(
    entries.length === 1
      ? `已将「${entries[0]?.displayName ?? entries[0]?.name ?? ''}」加入下载队列`
      : `已将 ${entries.length} 个项目加入下载队列`,
  );
}

function togglePin(path?: string): void {
  const s = activeSession.value;
  if (!s) return;
  const target = path !== undefined && path.trim() !== '' ? path : s.cwd;
  s.pin(path);
  notify(s.pins.includes(target) ? '已固定到快捷访问' : '已取消固定', 'files');
}

function onReorderPins(from: number, to: number): void {
  const s = activeSession.value;
  if (!s) return;
  const next = [...s.pins];
  if (from < 0 || from >= next.length || to < 0 || to >= next.length || from === to) return;
  const [moved] = next.splice(from, 1);
  if (!moved) return;
  next.splice(to, 0, moved);
  s.pins = next;
}

// ---- 模拟环境 --------------------------------------------------------------

function simulateDisconnect(): void {
  const s = activeSession.value;
  if (!s) return;
  if (permissionActive.value) return;
  if (!activity.value.online(s.server)) return;
  activity.value.disconnect(s.server);
  notify('已模拟断线');
}

function reconnect(): void {
  const s = activeSession.value;
  if (!s) return;
  const server = s.server;
  if (sim.state.reconnect?.server === server) sim.clearReconnect(server);
  pendingReconnectRetry = null;
  activity.value.reconnect(server);
  notify(activity.value.online(server) ? '已重新连接' : '正在重新连接…');
}

function toggleSimulationPermission(): void {
  if (permissionActive.value) {
    sim.clearPermission();
    notify('已恢复目录读取（模拟）', 'files');
    nextTick(focusApp);
    return;
  }
  const s = activeSession.value;
  if (!isFileTab.value || !s) return;
  if (!requireOnline() || reconnectActive.value) return;
  sim.triggerPermission(tab.value.key, s.server, s.cwd);
  activity.value.log('模拟权限不足 · ' + s.cwd, 'files', 'warn');
}

function startSimulationReconnect(): void {
  const s = activeSession.value;
  if (!isFileTab.value || !s) return;
  if (!activity.value.online(s.server) || permissionActive.value) return;
  const server = s.server;
  sim.startReconnect(server);
  activity.value.disconnect(server);
  activity.value.log('连接已断开，开始自动重连 · ' + server, 'connection', 'warn');
}

function openSimulationModal(kind: ModalFailureKind): void {
  sim.openModal(kind);
  activity.value.log(
    kind === 'recovery' ? '模拟配置损坏，进入启动恢复' : '模拟程序意外错误',
    'app',
    kind === 'recovery' ? 'warn' : 'error',
  );
}

function onSimulationNotify(text: string): void {
  notify(text, 'app');
}

function onModalDismiss(): void {
  sim.closeModal();
  nextTick(focusApp);
}

function onModalLogs(): void {
  sim.closeModal();
  panel.value = 'logs';
  nextTick(focusApp);
}

function onModalExit(): void {
  sim.closeModal();
  requestCloseWindow();
}

function onPermissionRetry(): void {
  if (!permissionActive.value) return;
  sim.clearPermission();
  notify('已重新读取当前目录（模拟）', 'files');
  nextTick(focusApp);
}

function onPermissionUp(): void {
  if (!permissionActive.value) return;
  sim.clearPermission();
  navigate('up');
}

function completeReconnect(server: string): void {
  if (sim.state.reconnect?.server !== server) return;
  pendingReconnectRetry = null;
  activity.value.reconnect(server);
  sim.clearReconnect(server);
  notify('已重新连接 · ' + server, 'connection');
}

function flushPendingReconnect(): void {
  const target = pendingReconnectRetry;
  pendingReconnectRetry = null;
  if (target && sim.state.reconnect?.server === target) completeReconnect(target);
}

function onReconnectRetry(): void {
  const target = sim.state.reconnect?.server;
  if (!target) return;
  if (dialog.value) {
    pendingReconnectRetry = target;
    return;
  }
  completeReconnect(target);
}

function onReconnectDisconnect(): void {
  const target = sim.state.reconnect?.server;
  if (!target) return;
  sim.clearReconnect(target);
  requestDisconnect(target);
}

function onReconnectDismiss(): void {
  const target = sim.state.reconnect?.server;
  if (!target) return;
  sim.clearReconnect(target);
  pendingReconnectRetry = null;
  notify('已停止自动重连，可手动重新连接', 'connection', 'warn');
  nextTick(focusApp);
}

function trapModalFocus(event: KeyboardEvent): void {
  const root = rootEl.value?.querySelector<HTMLElement>('.dialog-layer .dialog');
  if (!root) return;
  const focusables = Array.from(
    root.querySelectorAll<HTMLElement>('button, textarea, input, [tabindex="0"]'),
  ).filter((el) => !el.hasAttribute('disabled'));
  const first = focusables[0];
  const last = focusables[focusables.length - 1];
  if (!first || !last) return;
  const active = document.activeElement;
  if (event.shiftKey) {
    if (active === first || !root.contains(active)) {
      event.preventDefault();
      last.focus();
    }
  } else if (active === last || !root.contains(active)) {
    event.preventDefault();
    first.focus();
  }
}

function simulateConflict(): void {
  if (!requireWritable()) return;
  const s = activeSession.value;
  if (!s) return;
  const existing = s.rows.find((entry) => entry.name && !entry.name.includes('/'));
  if (!existing) {
    notify('当前目录没有可用于模拟冲突的项目', 'files', 'warn');
    return;
  }
  conflict.value = { session: s, name: existing.name, dir: existing.dir, queue: [] };
}

function togglePanel(page: 'jobs' | 'logs'): void {
  panel.value = panel.value === page ? null : page;
}

function openJobs(): void {
  panel.value = 'jobs';
}

function closePanel(): void {
  panel.value = null;
}

function onPanelChange(next: 'jobs' | 'logs' | null): void {
  panel.value = next;
}

function onDrawerLocate(server: string, path: string): void {
  connectServer(server);
  if (permissionActive.value) sim.clearPermission();
  const s = activeSession.value;
  if (!s || s.server !== server) {
    notify('无法定位到目标会话', 'transfer', 'warn');
    return;
  }
  const target = path && path.trim() !== '' ? path : s.cwd;
  const error = s.go(target);
  if (error) {
    notify(error, 'files', 'error');
    return;
  }
  onMoved();
}

function onDrawerNotify(text: string): void {
  notify(text);
}

function startDrawerResize(event: PointerEvent): void {
  event.preventDefault();
  drawerDragStartY = event.clientY;
  drawerDragStartH = drawerHeight.value;
  window.addEventListener('pointermove', onDrawerResizeMove);
  window.addEventListener('pointerup', stopDrawerResize, { once: true });
}

function onDrawerResizeMove(event: PointerEvent): void {
  const max = Math.max(220, Math.min(560, Math.floor(window.innerHeight * 0.62)));
  const next = drawerDragStartH + (drawerDragStartY - event.clientY);
  drawerHeight.value = Math.min(max, Math.max(150, next));
}

function stopDrawerResize(): void {
  window.removeEventListener('pointermove', onDrawerResizeMove);
}

// ---- 设置 / 连接页回调 -----------------------------------------------------

function onSettingsNotify(text: string): void {
  notify(text);
}

function onSettingsLogs(): void {
  panel.value = 'logs';
}

function onConnectionsNotify(text: string): void {
  notify(text, 'connection');
}

// ---- 键盘 ------------------------------------------------------------------

function handleEscape(): void {
  if (conflict.value) {
    onConflictCancel();
    return;
  }
  if (dialog.value) {
    closeDialog('app');
    return;
  }
  if (menu.value) {
    menu.value = null;
    return;
  }
  if (editingPath.value) {
    if (editSuggestion.value) {
      suggestionDismissed.value = true;
    } else {
      editingPath.value = false;
      pathDraft.value = '';
      focusApp();
    }
    return;
  }
  if (sideMode.value === 'fly') {
    sideMode.value = '';
    return;
  }
  if (panel.value) {
    panel.value = null;
    return;
  }
  if (permissionActive.value) {
    onPermissionRetry();
    return;
  }
  if (reconnectActive.value) {
    onReconnectDismiss();
    return;
  }
  const s = activeSession.value;
  if (!s) {
    focusApp();
    return;
  }
  if (s.query || searchExpanded.value) {
    s.filter('');
    s.clear();
    searchExpanded.value = false;
    focusApp();
    return;
  }
  if (infoOpen.value) infoOpen.value = false;
  else s.clear();
  focusApp();
}

function runShortcut(action: ShellShortcut): void {
  switch (action) {
    case 'search':
      activateSearch();
      return;
    case 'address':
      startEdit();
      return;
    case 'back':
      navigate('back');
      return;
    case 'forward':
      navigate('forward');
      return;
    case 'up':
      navigate('up');
      return;
    case 'refresh':
      refresh();
      return;
    case 'all':
      if (requireOnline()) {
        activeSession.value?.selectAll();
        nextTick(focusTable);
      }
      return;
    case 'mkdir':
      startInlineEdit('mkdir', '新建文件夹');
      return;
    case 'copy':
      openDialog('copy');
      return;
    case 'download':
      downloadSelected();
      return;
    case 'jobs':
      togglePanel('jobs');
      return;
    case 'upload':
      openDialog('upFile');
      return;
    case 'uploadFolder':
      openDialog('upFolder');
      return;
    case 'paste':
      openDialog('paste');
      return;
    case 'rename':
      startRename();
      return;
    case 'delete':
      openDialog('delete');
      return;
    case 'prev':
      moveSelection(-1);
      return;
    case 'next':
      moveSelection(1);
      return;
    case 'open':
      openSelected();
      return;
  }
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const tag = target.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  return target instanceof HTMLElement && target.isContentEditable;
}

function isNativeEnterControl(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return target.closest('button, a[href], summary, [role="button"]') !== null;
}

function onWindowKeydown(event: KeyboardEvent): void {
  if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return;
  if (windowState.value !== 'normal') return;
  if (sim.state.modal) {
    const targetEl = event.target instanceof Element ? event.target : null;
    const inModal = targetEl?.closest('.dialog-layer') != null;
    if (inModal) {
      if (event.key === 'Tab') trapModalFocus(event);
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      onModalDismiss();
    } else if (event.key === 'Tab') {
      event.preventDefault();
      trapModalFocus(event);
    } else {
      event.preventDefault();
    }
    return;
  }
  if (event.key === 'Escape') {
    event.preventDefault();
    handleEscape();
    return;
  }
  if (dialog.value || conflict.value) return;
  const target = event.target;
  if (isEditableTarget(target)) return;
  if (event.key === 'Enter' && isNativeEnterControl(target)) return;
  if (menu.value) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      moveMenuFocus(event.key === 'ArrowDown' ? 1 : -1);
      return;
    }
    if (event.key !== 'Tab') event.preventDefault();
    return;
  }
  if (target instanceof Element && target.closest('.drawer-host')) return;
  const action = mapShellShortcut(event);
  if (!action) return;
  if (!activeSession.value && action !== 'jobs') return;
  if ((permissionActive.value || reconnectActive.value) && action !== 'jobs') {
    event.preventDefault();
    return;
  }
  event.preventDefault();
  runShortcut(action);
}

function onDocumentPointerDown(event: PointerEvent): void {
  const target = event.target;
  if (!(target instanceof Element)) return;
  if (menu.value) {
    const menuEl = rootEl.value?.querySelector('.shell-menu');
    const insideMenu = menuEl instanceof HTMLElement && menuEl.contains(target);
    const trigger = target.closest(`[data-menu-trigger="${menu.value.id}"]`);
    if (!insideMenu && !trigger) menu.value = null;
  }
  if (sideMode.value === 'fly') {
    const sideEl = rootEl.value?.querySelector('.side');
    const insideSide = sideEl instanceof HTMLElement && sideEl.contains(target);
    const toggle = target.closest('[data-side-toggle]');
    if (!insideSide && !toggle) sideMode.value = '';
  }
}

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown);
  document.addEventListener('pointerdown', onDocumentPointerDown, true);
  nextTick(() => focusApp());
});

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown);
  document.removeEventListener('pointerdown', onDocumentPointerDown, true);
  window.removeEventListener('pointermove', onDrawerResizeMove);
  clearToasts();
});
</script>

<template>
  <div v-if="windowState !== 'normal'" class="rfm-standby" role="dialog" aria-label="RFM 模拟窗口">
    <div class="standby-card">
      <div class="standby-brand">
        <span class="logo-wrap"><Icon name="logo" :size="34" /></span>
        <b>RFM</b>
        <span class="env-pill"><i class="env-dot" />模拟环境</span>
      </div>
      <h2>{{ windowState === 'minimized' ? '窗口已最小化' : '窗口已关闭' }}</h2>
      <p>
        {{
          windowState === 'minimized'
            ? '窗口已最小化到当前页面，可随时恢复。'
            : '窗口已关闭（仅模拟当前页面），可重新打开继续使用。'
        }}
      </p>
      <div class="standby-actions">
        <button ref="standbyPrimary" class="sbtn is-primary" @click="onStandbyPrimary">
          <Icon name="expand" :size="16" />
          <span>{{ windowState === 'minimized' ? '恢复窗口' : '重新打开' }}</span>
        </button>
        <button class="sbtn is-outline" @click="resetDemo">
          <Icon name="refresh" :size="15" />
          <span>重置</span>
        </button>
      </div>
    </div>
  </div>

  <div
    v-show="windowState === 'normal'"
    ref="rootEl"
    class="rfm-shell"
    :class="[
      density,
      {
        fly: sideMode === 'fly',
        'has-drawer': !!panel,
        maximized,
      },
    ]"
    :style="rootStyle"
    tabindex="-1"
    aria-label="RFM 交互演示"
  >
    <TitleBar
      :tabs="tabSummaries"
      :active-key="tab.key"
      :maximized="maximized"
      @select="selectTab"
      @close="requestTabClose"
      @add="openConnections"
      @settings="openSettings"
      @minimize="minimizeWindow"
      @toggle-maximize="toggleMaximize"
      @close-window="requestCloseWindow"
      @toggle-side="toggleSide"
      @reorder="moveTab"
    />

    <SideBar
      v-show="isFileTab"
      :cwd="activeSession?.cwd ?? ''"
      :pins="activeSession?.pins ?? []"
      :server="activeSession?.server ?? ''"
      :online="online"
      @go="onSideGo"
      @unpin="togglePin"
      @add-pin="menuFromEvent('choosePin', $event)"
      @manage="openConnections"
      @switch-server="switchToOtherFileTab"
      @disconnect="requestActiveDisconnect"
      @reconnect="reconnect"
      @reorder-pins="onReorderPins"
      @close-side="closeSide"
    >
      <template #job>
        <ActiveJob :activity="activity" :server="activeSession?.server" @open="openJobs" />
      </template>
    </SideBar>

    <NavBar
      v-show="isFileTab"
      ref="navRef"
      :cwd="activeSession?.cwd ?? ''"
      :can-back="activeSession?.canBack ?? false"
      :can-forward="activeSession?.canForward ?? false"
      :pinned="tabPinned"
      :query="activeSession?.query ?? ''"
      :editing="editingPath"
      :draft="pathDraft"
      :suggestion="editSuggestion"
      :searching="searchActive"
      :disabled="fileOpsBlocked"
      :recursive="activeSession?.recursive ?? false"
      @back="navigate('back')"
      @forward="navigate('forward')"
      @up="navigate('up')"
      @refresh="refresh"
      @go="onSideGo"
      @address="startEdit"
      @pin="togglePin()"
      @console="openDialog('console')"
      @filter="onFilter"
      @recursive="onRecursive"
      @cancel-edit="onPathEditCanceled"
      @search-activate="activateSearch"
      @search-enter="onSearchEnter"
      @clear-search="clearSearch"
      @edit-input="onEditInput"
      @edit-enter="onEditEnter"
      @complete="onComplete"
    />

    <ToolBar
      v-show="isFileTab"
      :selected-count="activeSession?.selected.length ?? 0"
      :hidden="settings.hidden"
      :info="infoOpen"
      :disabled="fileOpsBlocked"
      @new-menu="menuFromEvent('new', $event)"
      @upload-menu="menuFromEvent('upload', $event)"
      @paste="openDialog('paste')"
      @download="downloadSelected"
      @rename="startRename"
      @copy="openDialog('copy')"
      @delete="openDialog('delete')"
      @toggle-hidden="toggleHidden"
      @view-menu="menuFromEvent('view', $event)"
      @toggle-info="infoOpen = !infoOpen"
    />

    <div v-show="isFileTab" class="main-area">
      <FileTable
        ref="tableRef"
        :entries="activeSession?.rows ?? []"
        :selected="activeSession?.selected ?? []"
        :sort="activeSession?.sort ?? 'name'"
        :desc="activeSession?.desc ?? false"
        :query="activeSession?.query ?? ''"
        :show-permission="settings.showPermission"
        :permission-format="settings.permissionFormat"
        :searching-tree="searchingTree"
        @sort="onSort"
        @row="onRowClick"
        @open="openSelected"
        @context="onRowContext"
        @blank="onBlankContext"
        @commit-edit="onCommitEdit"
        @clear-query="clearSearch"
        @mkdir="startInlineEdit('mkdir', '新建文件夹')"
      />
      <InfoPanel
        :open="infoOpen"
        :cwd="activeSession?.cwd ?? ''"
        :selected="selectedEntries"
        :show-permission="settings.showPermission"
        :permission-format="settings.permissionFormat"
        @close="infoOpen = false"
        @download="downloadSelected"
      />
      <FailureState
        v-if="permissionActive"
        kind="permission"
        :server="activeSession?.server ?? ''"
        :can-up="sim.state.permission?.canUp ?? false"
        @retry="onPermissionRetry"
        @up="onPermissionUp"
        @notify="onSimulationNotify"
      />
      <FailureState
        v-else-if="reconnectActive"
        kind="reconnect"
        :server="sim.state.reconnect?.server ?? ''"
        :can-up="false"
        @retry="onReconnectRetry"
        @disconnect="onReconnectDisconnect"
        @dismiss="onReconnectDismiss"
        @notify="onSimulationNotify"
      />
      <div v-if="!online && !reconnectActive" class="offline-cover">
        <Icon name="cloud" :size="38" />
        <b>连接已断开</b>
        <p>已模拟 {{ activeSession?.server }} 断线，当前目录暂不可操作。</p>
        <button class="sbtn is-primary" @click="reconnect">
          <Icon name="refresh" :size="16" />
          <span>重新连接</span>
        </button>
      </div>
    </div>

    <div v-show="!isFileTab" class="page-host">
      <SettingsPage
        v-show="tab.kind === 'settings'"
        :key="settingsKey"
        :settings="settings"
        :activity="activity"
        @notify="onSettingsNotify"
        @logs="onSettingsLogs"
        @reset="resetDemo"
      />

      <ConnectionsPage
        v-show="tab.kind === 'connections'"
        :key="connectionsKey"
        :servers="openFileServers"
        @connect="connectServer"
        @notify="onConnectionsNotify"
        @cancel="closeActiveTab"
      />
    </div>

    <div v-if="panel" class="drawer-host">
      <div
        class="drawer-grip"
        role="separator"
        aria-label="拖动调整抽屉高度"
        @pointerdown="startDrawerResize"
      />
      <ActivityDrawer
        :activity="activity"
        :panel="panel"
        :server="activeSession?.server"
        @change="onPanelChange"
        @close="closePanel"
        @locate="onDrawerLocate"
        @notify="onDrawerNotify"
      />
    </div>

    <StatusBar
      :online="online"
      :query="activeSession?.query ?? ''"
      :visible-count="activeSession?.rows.length ?? 0"
      :selected-count="activeSession?.selected.length ?? 0"
      :selected-size="selectedSize"
      :unfinished-jobs="unfinishedCount"
      :job-summary="jobSummary"
      :panel="panel"
      :page-kind="tab.kind"
      @env-menu="menuFromEvent('env', $event)"
      @reconnect="reconnect"
      @jobs="togglePanel('jobs')"
      @logs="togglePanel('logs')"
      @reset="resetDemo"
    />

    <ShellMenu
      v-if="menu"
      :items="menuItems"
      :x="menu.x"
      :y="menu.y"
      :app-width="appSize.width"
      :app-height="appSize.height"
      @select="onMenuSelect"
    />

    <ShellDialog
      v-if="dialog && dialogModel"
      :key="dialog.seq"
      :model="dialogModel"
      :error="dialog.error"
      @confirm="confirmDialog"
      @cancel="closeDialog()"
    />

    <ConflictDialog
      v-if="conflict"
      :session="conflict.session"
      :name="conflict.name"
      :dir="conflict.dir"
      @cancel="onConflictCancel"
      @resolve="onConflictResolve"
    />

    <FailureState
      v-if="modalFailure"
      :kind="modalFailure"
      :server="activeSession?.server ?? ''"
      :can-up="false"
      @dismiss="onModalDismiss"
      @logs="onModalLogs"
      @exit="onModalExit"
      @notify="onSimulationNotify"
    />

    <div v-if="toasts.length" class="toast-stack" aria-live="polite">
      <div
        v-for="item in toasts"
        :key="item.id"
        class="toast"
        :class="'toast-' + item.level"
        role="status"
      >
        <Icon :name="toastIcon(item.level)" :size="16" class="toast-icon" />
        <span class="toast-text">{{ item.text }}</span>
        <button
          v-if="item.closable"
          type="button"
          class="sbtn is-icon toast-close"
          title="关闭提示"
          aria-label="关闭提示"
          @click="dismissToast(item.id)"
        >
          <Icon name="close" :size="13" />
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.rfm-standby {
  min-height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
}

.standby-card {
  width: min(360px, 100%);
  padding: 26px 26px 22px;
  background: #fff;
  border: 1px solid #ccd4e1;
  border-radius: 12px;
  box-shadow: 0 2px 5px #182d4810, 0 10px 30px #182d4810;
  color: var(--ink, #1b2639);
  text-align: center;
}

.standby-brand {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  font-size: 16px;
  font-weight: 700;
  letter-spacing: 0.5px;
}

.standby-brand .logo-wrap {
  width: 34px;
  height: 34px;
  display: flex;
  align-items: center;
  justify-content: center;
}

.logo-wrap :deep(svg),
.logo-wrap :deep(img) {
  width: 34px;
  height: 34px;
}

.env-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  margin-left: 4px;
  padding: 0 8px;
  height: 22px;
  border-radius: 6px;
  background: #e8f0ff;
  color: #1f59c9;
  font-size: 11px;
  font-weight: 600;
}

.env-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: #2164eb;
  display: block;
}

.standby-card h2 {
  margin-top: 16px;
  font-size: 17px;
  font-weight: 600;
}

.standby-card p {
  margin-top: 8px;
  color: var(--mut, #5d6c80);
  font-size: 13px;
  line-height: 1.6;
}

.standby-actions {
  display: flex;
  justify-content: center;
  gap: 8px;
  margin-top: 20px;
}

.rfm-shell {
  --rfm-left: 196px;
  --rfm-tab: 42px;
  --rfm-bar: 56px;
  --rfm-foot: 32px;
  --rfm-s: var(--s, 14px);
  position: relative;
  display: grid;
  grid-template-columns: var(--rfm-left) minmax(0, 1fr);
  grid-template-rows: var(--rfm-tab) var(--rfm-bar) 52px minmax(0, 1fr) auto var(--rfm-foot);
  height: 100%;
  max-width: 1392px;
  margin: 0 auto;
  background: #fff;
  border: 1px solid #ccd4e1;
  border-radius: 10px;
  box-shadow: 0 2px 5px #182d4810, 0 10px 30px #182d4810;
  color: var(--ink, #1b2639);
  font: 400 var(--rfm-s) / 1.45 var(--rfm-font-sans);
  isolation: isolate;
  overflow: hidden;
  outline: none;
  user-select: none;
}

.rfm-shell.maximized {
  position: fixed;
  inset: 0;
  z-index: 40;
  width: 100vw;
  height: 100vh;
  max-width: none;
  margin: 0;
  border: 0;
  border-radius: 0;
  box-shadow: none;
}

.main-area {
  grid-column: 2;
  grid-row: 4;
  position: relative;
  display: flex;
  min-width: 0;
  min-height: 0;
}

.page-host {
  grid-column: 1 / -1;
  grid-row: 2 / 6;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background: #fff;
}

.page-fallback {
  flex: 1 1 auto;
  min-height: 0;
  overflow: auto;
  padding: 24px 28px;
  display: flex;
  flex-direction: column;
  gap: 14px;
  color: var(--ink, #1b2639);
  font-size: 13px;
}

.pf-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.pf-head h2 {
  font-size: 17px;
  font-weight: 600;
}

.pf-tag {
  margin-left: 4px;
  padding: 0 8px;
  height: 22px;
  line-height: 22px;
  border-radius: 6px;
  background: #e8f0ff;
  color: #1f59c9;
  font-size: 11px;
  font-weight: 600;
}

.pf-note {
  color: var(--mut, #5d6c80);
  line-height: 1.7;
  max-width: 560px;
}

.pf-props {
  display: grid;
  grid-template-columns: 110px 1fr;
  gap: 10px 12px;
  max-width: 360px;
  margin: 0;
}

.pf-props dt {
  color: #718098;
}

.preset-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-width: 360px;
}

.preset-row {
  justify-content: flex-start;
  height: 42px;
  gap: 10px;
  border: 1px solid var(--line, #e4e8ef);
  border-radius: 8px;
  padding: 0 12px;
}

.preset-row small {
  margin-left: auto;
  color: var(--soft, #8490a3);
  font-size: 12px;
}

.pf-actions {
  margin-top: 6px;
}

.drawer-grip {
  position: absolute;
  left: 0;
  right: 0;
  top: -4px;
  height: 9px;
  cursor: ns-resize;
  z-index: 8;
}

.drawer-grip::after {
  content: '';
  position: absolute;
  left: 50%;
  top: 3px;
  width: 42px;
  height: 4px;
  margin-left: -21px;
  border-radius: 3px;
  background: transparent;
  transition: background 0.12s ease;
}

.drawer-grip:hover::after {
  background: #c1cddd;
}

.offline-cover {
  position: absolute;
  inset: 0;
  z-index: 6;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 20px;
  text-align: center;
  background: rgba(248, 250, 253, 0.96);
  color: #44546b;
  font-size: calc(var(--rfm-s) - 1px);
}

.offline-cover :deep(svg) {
  color: #7b8ca3;
}

.offline-cover b {
  font-size: calc(var(--rfm-s) + 2px);
  color: var(--ink, #1b2639);
}

.offline-cover p {
  color: var(--mut, #5d6c80);
}

.toast-stack {
  position: absolute;
  right: 20px;
  bottom: calc(var(--rfm-foot, 32px) + 12px);
  z-index: 18;
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 8px;
  max-width: min(460px, calc(100% - 24px));
  pointer-events: none;
}

.rfm-shell.has-drawer .toast-stack {
  bottom: calc(var(--rfm-foot, 32px) + var(--rfm-drawer-h, 210px) + 22px);
}

.toast {
  pointer-events: auto;
  display: flex;
  align-items: center;
  gap: 9px;
  min-height: 44px;
  padding: 9px 12px 9px 14px;
  border-radius: 12px;
  border: 1px solid var(--line, #e4e8ef);
  background: #fff;
  color: var(--ink, #1b2639);
  font-size: calc(var(--rfm-s) - 1px);
  line-height: 1.45;
  box-shadow: 0 4px 16px rgba(17, 36, 64, 0.14), 0 1px 3px rgba(17, 36, 64, 0.08);
  overflow-wrap: anywhere;
}

.toast-icon {
  flex: none;
}

.toast-success .toast-icon {
  color: #059768;
}

.toast-info .toast-icon {
  color: var(--blue, #2164eb);
}

.toast-warning .toast-icon {
  color: #b87512;
}

.toast-error .toast-icon {
  color: #cf3445;
}

.toast-error {
  border-color: #f0d3d7;
}

.toast-text {
  min-width: 0;
}

.toast-close {
  width: 22px;
  height: 22px;
  color: #6b7789;
  flex: none;
}

.toast-close:hover {
  background: #f0f3f7;
  color: #1b2639;
}

@media (max-width: 548px) {
  .toast-stack {
    right: 12px;
    left: 12px;
    max-width: none;
    align-items: stretch;
  }
}

.rfm-shell :deep(.toolbar) {
  padding-left: 18px;
}

@media (max-width: 1080px) {
  .rfm-shell {
    --rfm-left: 177px;
  }

  .rfm-shell :deep(.toolbar) {
    padding-left: 15px;
  }
}

@media (max-width: 942px) {
  .rfm-shell {
    --rfm-left: 160px;
  }
}

@media (max-width: 818px) {
  .rfm-shell {
    --rfm-left: 150px;
  }
}

@media (max-width: 712px) {
  .rfm-shell {
    --rfm-left: 0px;
  }

  .rfm-shell :deep(.toolbar) {
    padding-left: 10px;
  }

  .rfm-shell :deep(.side) {
    display: none;
  }

  .rfm-shell.fly :deep(.side) {
    display: flex;
    grid-area: auto;
    position: absolute;
    z-index: 9;
    inset: var(--rfm-tab) auto var(--rfm-foot) 0;
    width: 197px;
    background: #f5f8fc;
    border-right: 1px solid #d6e0ec;
    box-shadow: 4px 5px 20px #162c4720;
  }
}

@media (max-width: 548px) {
  .rfm-shell {
    --rfm-tab: 40px;
    --rfm-bar: 50px;
  }

  .rfm-shell :deep(.toolbar) {
    padding-left: 7px;
  }

  .page-fallback {
    padding: 16px;
  }
}

@media (max-width: 360px) {
  .rfm-shell :deep(.toolbar) {
    padding-left: 4px;
  }
}
</style>
