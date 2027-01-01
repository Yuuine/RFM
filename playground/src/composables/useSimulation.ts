import { reactive } from 'vue';

export type ModalFailureKind = 'recovery' | 'crash';

export interface PermissionFailure {
  tabKey: number;
  server: string;
  cwd: string;
  canUp: boolean;
}

export interface ReconnectFailure {
  server: string;
}

/**
 * 模拟环境状态：权限不足与自动重连绑定活动文件标签；启动恢复/崩溃为整窗口模态；
 * 模拟终端按服务器会话计数（由控制台预览“保持运行”保留，可在再次打开时结束）。
 */
export function createSimulation() {
  const state = reactive({
    permission: null as PermissionFailure | null,
    reconnect: null as ReconnectFailure | null,
    modal: null as ModalFailureKind | null,
    terminals: {} as Record<string, number>,
  });

  function triggerPermission(tabKey: number, server: string, cwd: string): void {
    state.permission = { tabKey, server, cwd, canUp: cwd !== '/' };
  }

  function clearPermission(): void {
    state.permission = null;
  }

  function clearPermissionForTab(tabKey: number): void {
    if (state.permission?.tabKey === tabKey) state.permission = null;
  }

  function clearPermissionForServer(server: string): void {
    if (state.permission?.server === server) state.permission = null;
  }

  function startReconnect(server: string): void {
    state.reconnect = { server };
  }

  function clearReconnect(server?: string): void {
    if (server === undefined || state.reconnect?.server === server) {
      state.reconnect = null;
    }
  }

  function openModal(kind: ModalFailureKind): void {
    state.modal = kind;
  }

  function closeModal(): void {
    state.modal = null;
  }

  function terminalCount(server: string): number {
    return state.terminals[server] ?? 0;
  }

  function totalTerminals(): number {
    return Object.values(state.terminals).reduce((sum, count) => sum + count, 0);
  }

  function addTerminal(server: string, count = 1): void {
    if (!server || !Number.isFinite(count) || count <= 0) return;
    state.terminals[server] = terminalCount(server) + Math.floor(count);
  }

  /** 结束指定服务器的终端（省略 server 时结束全部），返回结束的数量。 */
  function endTerminals(server?: string): number {
    if (server === undefined) {
      const total = totalTerminals();
      for (const key of Object.keys(state.terminals)) delete state.terminals[key];
      return total;
    }
    const removed = terminalCount(server);
    if (removed > 0) delete state.terminals[server];
    return removed;
  }

  function reset(): void {
    state.permission = null;
    state.reconnect = null;
    state.modal = null;
    for (const key of Object.keys(state.terminals)) delete state.terminals[key];
  }

  return {
    state,
    triggerPermission,
    clearPermission,
    clearPermissionForTab,
    clearPermissionForServer,
    startReconnect,
    clearReconnect,
    openModal,
    closeModal,
    terminalCount,
    totalTerminals,
    addTerminal,
    endTerminals,
    reset,
  };
}

export type Simulation = ReturnType<typeof createSimulation>;
