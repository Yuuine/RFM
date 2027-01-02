import { computed, ref, shallowRef } from 'vue';
import type { Activity } from '../model/activity';
import { createSession } from '../model/files';
import type { Session } from '../model/files';

export type TabKind = 'file' | 'settings' | 'connections';

export interface TabItem {
  key: number;
  kind: TabKind;
  server: string;
  /** 仅文件/远程会话标签持有；设置与连接页为 null。 */
  session: Session | null;
}

export interface TabSummary {
  key: number;
  kind: TabKind;
  server: string;
  cwd: string;
  online: boolean;
}

/**
 * 多标签生命周期与状态：文件标签各自持有独立会话并按服务器名缓存；
 * 设置页与连接页各只允许一个标签，激活时复用。所有操作返回当前激活标签是否变化。
 */
export function useTabs(getActivity: () => Activity) {
  let cache = new Map<string, Session>();
  let nextKey = 2;

  function buildInitial(): TabItem[] {
    cache = new Map<string, Session>();
    const serve = createSession('serve1');
    serve.pick('projects');
    const dev = createSession('dev-box', '~/projects');
    cache.set('serve1', serve);
    cache.set('dev-box', dev);
    nextKey = 2;
    return [
      { key: 1, kind: 'file', server: 'serve1', session: serve },
      { key: 2, kind: 'file', server: 'dev-box', session: dev },
    ];
  }

  const tabs = shallowRef<TabItem[]>(buildInitial());
  const activeKey = ref(1);
  const activeTab = computed<TabItem>(
    () => tabs.value.find((item) => item.key === activeKey.value) ?? tabs.value[0]!,
  );
  const activeSession = computed<Session | null>(() => activeTab.value.session);
  const summaries = computed<TabSummary[]>(() =>
    tabs.value.map((item) => ({
      key: item.key,
      kind: item.kind,
      server: item.server,
      cwd: item.session ? item.session.cwd : '',
      online: item.kind === 'file' ? getActivity().online(item.server) : true,
    })),
  );

  function activate(key: number): boolean {
    if (key === activeKey.value) return false;
    activeKey.value = key;
    return true;
  }

  function select(key: number): boolean {
    if (!tabs.value.some((item) => item.key === key)) return false;
    return activate(key);
  }

  function close(key: number): boolean {
    const list = tabs.value;
    if (list.length <= 1) return false;
    const index = list.findIndex((item) => item.key === key);
    if (index < 0) return false;
    const remaining = list.filter((item) => item.key !== key);
    if (key === activeKey.value) {
      const next = remaining[Math.max(0, index - 1)];
      if (next) activeKey.value = next.key;
    }
    tabs.value = remaining;
    return true;
  }

  function connect(server: string): boolean {
    const open = tabs.value.find((item) => item.kind === 'file' && item.server === server);
    if (open) return activate(open.key);
    let session = cache.get(server);
    if (!session) {
      session = createSession(server);
      cache.set(server, session);
    }
    const item: TabItem = { key: ++nextKey, kind: 'file', server, session };
    tabs.value = [...tabs.value, item];
    activeKey.value = item.key;
    return true;
  }

  function openSingle(kind: 'settings' | 'connections', server: string): boolean {
    const open = tabs.value.find((item) => item.kind === kind);
    if (open) return activate(open.key);
    const item: TabItem = { key: ++nextKey, kind, server, session: null };
    tabs.value = [...tabs.value, item];
    activeKey.value = item.key;
    return true;
  }

  function openSettings(): boolean {
    return openSingle('settings', '设置');
  }

  function openConnections(): boolean {
    return openSingle('connections', '连接');
  }

  function move(fromKey: number, toKey: number): void {
    const list = tabs.value;
    const from = list.findIndex((item) => item.key === fromKey);
    const to = list.findIndex((item) => item.key === toKey);
    if (from < 0 || to < 0 || from === to) return;
    const next = [...list];
    const [moved] = next.splice(from, 1);
    if (!moved) return;
    next.splice(to, 0, moved);
    tabs.value = next;
  }

  function reset(): void {
    tabs.value = buildInitial();
    activeKey.value = tabs.value[0]?.key ?? 1;
  }

  /**
   * 关闭窗口后不恢复标签页时使用：丢弃文件/设置标签与会话缓存，只保留（或创建）单个连接标签。
   * 不重建示例文件会话来顶替其它标签，也不影响已挂载的连接页配置。
   */
  function openConnectionsOnly(): void {
    cache = new Map<string, Session>();
    const existing = tabs.value.find((item) => item.kind === 'connections');
    const tab: TabItem =
      existing ?? { key: ++nextKey, kind: 'connections', server: '连接', session: null };
    tabs.value = [tab];
    activeKey.value = tab.key;
  }

  return {
    tabs,
    activeKey,
    activeTab,
    activeSession,
    summaries,
    select,
    close,
    connect,
    openSettings,
    openConnections,
    openConnectionsOnly,
    move,
    reset,
  };
}
