export type MenuId = 'new' | 'upload' | 'view' | 'context' | 'blank' | 'choosePin' | 'env';

export type Density = '' | 'dense' | 'air';

export interface MenuItem {
  kind: 'item' | 'divider' | 'section';
  label?: string;
  icon?: string;
  hint?: string;
  action?: string;
  value?: string;
  disabled?: boolean;
  danger?: boolean;
  checked?: boolean;
}

export interface MenuContext {
  selectedCount: number;
  /** 恰好选中一个目录时为其名称，否则为 null。 */
  selectedDirName: string | null;
  cwd: string;
  pins: readonly string[];
  density: Density;
  hidden: boolean;
  info: boolean;
  online: boolean;
  searchingTree: boolean;
  server: string;
  /** 当前激活标签是否为文件会话标签。 */
  fileTab: boolean;
  permissionActive: boolean;
  reconnectActive: boolean;
}

const DIVIDER: MenuItem = { kind: 'divider' };

function item(label: string, icon: string, action: string, extra: Partial<MenuItem> = {}): MenuItem {
  return { kind: 'item', label, icon, action, ...extra };
}

function section(label: string): MenuItem {
  return { kind: 'section', label };
}

function joinAbs(cwd: string, name: string): string {
  return (cwd === '/' ? '' : cwd) + '/' + name;
}

function densityItems(ctx: MenuContext): MenuItem[] {
  return [
    section('列表密度'),
    item('紧凑', 'list', 'density', { value: 'dense', checked: ctx.density === 'dense' }),
    item('标准', 'list', 'density', { value: '', checked: ctx.density === '' }),
    item('宽松', 'list', 'density', { value: 'air', checked: ctx.density === 'air' }),
  ];
}

function viewToggles(ctx: MenuContext): MenuItem[] {
  return [
    item('显示隐藏文件', 'eye', 'hidden', { checked: ctx.hidden }),
    item('详细信息', 'detail', 'detail', { checked: ctx.info }),
  ];
}

function uploadItems(ctx: MenuContext): MenuItem[] {
  const blocked = !ctx.online || ctx.searchingTree;
  return [
    item('上传文件', 'file', 'upFile', { hint: 'Ctrl+U', disabled: blocked }),
    item('上传文件夹', 'folder', 'upFolder', { hint: 'Ctrl+Shift+U', disabled: blocked }),
    DIVIDER,
    item('粘贴上传', 'paste', 'paste', { hint: 'Ctrl+V', disabled: blocked }),
  ];
}

function commonItems(ctx: MenuContext): MenuItem[] {
  const locked = ctx.searchingTree;
  const items: MenuItem[] = [
    item(locked ? '定位到所在目录' : '打开', 'open', 'open', {
      hint: 'Enter',
      disabled: ctx.selectedCount !== 1,
    }),
    item('下载', 'download', 'download', { hint: 'Ctrl+D', disabled: ctx.selectedCount === 0 || locked }),
    item('复制路径', 'copy', 'copy', {
      hint: 'Ctrl+Shift+C',
      disabled: ctx.selectedCount === 0 || locked,
    }),
    item('重命名', 'rename', 'rename', { hint: 'F2', disabled: ctx.selectedCount !== 1 || locked }),
  ];
  if (!locked && ctx.selectedCount === 1 && ctx.selectedDirName !== null) {
    const target = joinAbs(ctx.cwd, ctx.selectedDirName);
    items.push(
      item(ctx.pins.includes(target) ? '取消固定' : '固定到快捷访问', 'pin', 'pin', { value: target }),
    );
  }
  items.push(item('详细信息', 'info', 'info', { disabled: ctx.selectedCount === 0 }));
  items.push(DIVIDER);
  items.push(
    item('删除', 'trash', 'delete', {
      hint: 'Delete',
      danger: true,
      disabled: ctx.selectedCount === 0 || locked,
    }),
  );
  return items;
}

/** 按菜单标识生成菜单项；纯函数，依据上下文决定文案、勾选与禁用状态。 */
export function buildMenuItems(id: MenuId, ctx: MenuContext): MenuItem[] {
  switch (id) {
    case 'new':
      return [
        item('新建文件夹', 'folder', 'mkdir', {
          hint: 'Ctrl+Shift+N',
          disabled: !ctx.online || ctx.searchingTree,
        }),
        item('新建文件', 'file', 'touch', { disabled: !ctx.online || ctx.searchingTree }),
      ];
    case 'upload':
      return uploadItems(ctx);
    case 'view':
      return [...densityItems(ctx), DIVIDER, ...viewToggles(ctx)];
    case 'context':
      return commonItems(ctx);
    case 'blank':
      return [
        ...buildMenuItems('new', ctx),
        DIVIDER,
        ...uploadItems(ctx),
        DIVIDER,
        item('全选', 'check', 'all', { hint: 'Ctrl+A' }),
        item('刷新', 'refresh', 'refresh', { hint: 'F5' }),
        DIVIDER,
        ...viewToggles(ctx),
      ];
    case 'choosePin': {
      const items: MenuItem[] = [
        item(
          ctx.pins.includes(ctx.cwd) ? '取消固定当前目录' : '固定当前目录',
          'star',
          'pin',
          { value: '' },
        ),
      ];
      if (ctx.selectedCount === 1 && ctx.selectedDirName !== null && !ctx.searchingTree) {
        const target = joinAbs(ctx.cwd, ctx.selectedDirName);
        items.push(
          item(
            ctx.pins.includes(target) ? '取消固定所选目录' : '固定所选目录',
            'folder',
            'pin',
            { value: target },
          ),
        );
      }
      return items;
    }
    case 'env': {
      const connectionBlocked = !ctx.fileTab || ctx.permissionActive;
      return [
        section('连接模拟'),
        ctx.online
          ? item('模拟断线', 'cloud', 'disconnect', { hint: ctx.server, disabled: connectionBlocked })
          : item('重新连接', 'refresh', 'reconnect', { hint: ctx.server, disabled: !ctx.fileTab }),
        item('模拟重名上传（冲突）', 'upload', 'conflict', { disabled: ctx.online === false || connectionBlocked }),
        section('异常模拟'),
        item(
          ctx.permissionActive ? '恢复目录读取' : '权限不足（当前标签）',
          'shield',
          'sim-permission',
          {
            disabled:
              !ctx.fileTab ||
              (!ctx.permissionActive && (ctx.online === false || ctx.reconnectActive)),
          },
        ),
        item('自动重连（当前标签）', 'refresh', 'sim-reconnect', {
          disabled:
            !ctx.fileTab || ctx.online === false || ctx.reconnectActive || ctx.permissionActive,
        }),
        item('启动恢复（配置损坏）', 'folder', 'sim-recovery'),
        item('程序错误（崩溃）', 'info', 'sim-crash'),
        DIVIDER,
        item('重置演示', 'refresh', 'reset'),
      ];
    }
  }
}
