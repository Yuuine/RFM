export const HOME = '/home/demo';

export interface DirNode {
  name: string;
  dir: true;
  size: number;
  time: string;
  mode: string;
  children: Map<string, FsNode>;
}

export interface FileNode {
  name: string;
  dir: false;
  size: number;
  time: string;
  mode: string;
  children: null;
}

export type FsNode = DirNode | FileNode;

export const MODE_DIR = '0755';
export const MODE_FILE = '0644';
const MODE_EXEC = '0755';
const MODE_PRIVATE = '0600';

export function makeDir(name: string, time: string, mode: string = MODE_DIR): DirNode {
  return { name, dir: true, size: 0, time, mode, children: new Map<string, FsNode>() };
}

export function makeFile(
  name: string,
  size: number,
  time: string,
  mode: string = MODE_FILE,
): FileNode {
  return { name, dir: false, size, time, mode, children: null };
}

function addDir(parent: DirNode, name: string, time: string, mode?: string): DirNode {
  const node = makeDir(name, time, mode);
  parent.children.set(name, node);
  return node;
}

function addFile(
  parent: DirNode,
  name: string,
  size: number,
  time: string,
  mode?: string,
): FileNode {
  const node = makeFile(name, size, time, mode);
  parent.children.set(name, node);
  return node;
}

export function findNode(root: DirNode, absPath: string): FsNode | null {
  if (absPath === '/') return root;
  let node: FsNode = root;
  const segments = absPath.slice(1).split('/');
  for (const segment of segments) {
    if (!node.dir) return null;
    const next = node.children.get(segment);
    if (!next) return null;
    node = next;
  }
  return node;
}

export function buildFileSystem(): DirNode {
  const root = makeDir('/', '2026-12-01 09:00');

  const etc = addDir(root, 'etc', '2026-12-18 08:15');
  addFile(etc, 'hosts', 214, '2026-11-02 11:20');
  addFile(etc, 'os-release', 386, '2026-10-12 09:05');
  addFile(etc, 'passwd', 1284, '2026-12-18 08:15');

  const tmp = addDir(root, 'tmp', '2026-12-31 22:10', '1777');
  addFile(tmp, 'rfm-trace.log', 18432, '2026-12-31 22:10');
  addFile(tmp, 'session-demo.lock', 0, '2026-12-31 20:02');

  const varDir = addDir(root, 'var', '2026-12-30 03:00');
  const logDir = addDir(varDir, 'log', '2026-12-31 23:58');
  addFile(logDir, 'syslog', 1048576, '2026-12-31 23:58');
  addFile(logDir, 'app.log', 65536, '2026-12-31 21:36');

  const homeDir = addDir(root, 'home', '2026-11-20 10:00');
  const demo = addDir(homeDir, 'demo', '2026-12-31 21:40');

  const backup = addDir(demo, 'backup', '2026-12-30 02:32');
  const backupLatest = addDir(backup, 'db-2026-12-30', '2026-12-30 02:30');
  addFile(backupLatest, 'rfm_prod.sql.gz', 52428800, '2026-12-30 02:30', MODE_PRIVATE);
  addFile(backupLatest, 'manifest.json', 412, '2026-12-30 02:31', MODE_PRIVATE);
  const backupPrev = addDir(backup, 'db-2026-12-23', '2026-12-23 02:30');
  addFile(backupPrev, 'rfm_prod.sql.gz', 49807360, '2026-12-23 02:30', MODE_PRIVATE);
  addFile(backupPrev, 'manifest.json', 409, '2026-12-23 02:31', MODE_PRIVATE);
  const backupConfig = addDir(backup, 'config-2026-12-28', '2026-12-28 18:05');
  addFile(backupConfig, 'settings.json', 2314, '2026-12-28 18:05', MODE_PRIVATE);
  addFile(backupConfig, 'nginx.conf', 1876, '2026-12-28 18:05');
  addFile(backup, 'README.txt', 320, '2026-12-30 02:32');

  const chromium = addDir(demo, 'chromium-cdp-2', '2026-12-31 19:12');
  const chromiumDefault = addDir(chromium, 'Default', '2026-12-31 19:12');
  addFile(chromiumDefault, 'Preferences', 53248, '2026-12-31 19:12');
  addFile(chromiumDefault, 'Bookmarks', 2048, '2026-12-20 14:30');
  addFile(chromiumDefault, 'History', 1048576, '2026-12-31 19:12', MODE_PRIVATE);
  const chromiumCache = addDir(chromium, 'GrShaderCache', '2026-12-31 19:10');
  addFile(chromiumCache, 'data_0', 262144, '2026-12-31 19:10');
  addFile(chromiumCache, 'data_1', 131072, '2026-12-30 17:44');
  addFile(chromium, 'Local State', 1024, '2026-12-31 19:12');
  addFile(chromium, 'DevToolsActivePort', 12, '2026-12-31 19:12');

  const markdown = addDir(demo, 'markdown', '2026-12-30 22:40');
  addFile(markdown, '周会纪要-2026-12-29.md', 4280, '2026-12-29 18:10');
  addFile(markdown, '发布清单-v0.1.5.md', 3160, '2026-12-30 22:40');
  addFile(markdown, '设计评审记录.md', 5940, '2026-12-27 16:25');
  addFile(markdown, '草稿.md', 880, '2026-12-30 21:05');

  const penpot = addDir(demo, 'penpot', '2026-12-31 15:20');
  addFile(penpot, 'RemoteFileManager-UI.penpot', 4218880, '2026-12-31 15:20');
  addFile(penpot, 'tokens.json', 7240, '2026-12-30 11:02');
  const penpotExports = addDir(penpot, 'exports', '2026-12-31 15:22');
  addFile(penpotExports, 'home-connected@2x.png', 642560, '2026-12-31 15:22');
  addFile(penpotExports, 'remote-view@2x.png', 884736, '2026-12-31 15:22');
  addFile(penpotExports, 'close-confirm.svg', 18240, '2026-12-31 15:22');

  const pgdata = addDir(demo, 'pgdata-16', '2026-12-31 03:00', '0700');
  addFile(pgdata, 'PG_VERSION', 3, '2026-11-08 09:30', MODE_PRIVATE);
  addFile(pgdata, 'postgresql.conf', 28934, '2026-12-20 10:12', MODE_PRIVATE);
  addFile(pgdata, 'pg_hba.conf', 4865, '2026-12-20 10:12', MODE_PRIVATE);
  addFile(pgdata, 'postmaster.pid', 78, '2026-12-31 03:00', MODE_PRIVATE);
  const pgBase = addDir(pgdata, 'base', '2026-12-31 03:00', '0700');
  const pgDb = addDir(pgBase, '16384', '2026-12-31 03:00', '0700');
  addFile(pgDb, '1259', 73728, '2026-12-31 03:00', MODE_PRIVATE);
  addFile(pgDb, '2619', 8192, '2026-12-31 03:00', MODE_PRIVATE);
  const pgGlobal = addDir(pgdata, 'global', '2026-12-31 03:00', '0700');
  addFile(pgGlobal, 'pg_control', 8192, '2026-12-31 03:00', MODE_PRIVATE);
  const pgLog = addDir(pgdata, 'log', '2026-12-31 03:00', '0700');
  addFile(pgLog, 'postgresql-2026-12-31.log', 245760, '2026-12-31 22:00', MODE_PRIVATE);

  const projects = addDir(demo, 'projects', '2026-12-31 20:15');
  const projRfm = addDir(projects, 'rfm', '2026-12-31 20:15');
  const projRfmSrc = addDir(projRfm, 'src', '2026-12-31 20:12');
  addFile(projRfmSrc, 'main.rs', 18420, '2026-12-31 20:12');
  addFile(projRfmSrc, 'app.rs', 41288, '2026-12-31 20:10');
  addFile(projRfmSrc, 'lib.rs', 1024, '2026-12-28 13:45');
  addFile(projRfm, 'Cargo.toml', 2318, '2026-12-30 09:20');
  addFile(projRfm, 'Cargo.lock', 68420, '2026-12-30 09:20');
  addFile(projRfm, 'README.md', 5230, '2026-12-29 21:05');
  const projArke = addDir(projects, 'arke-notes', '2026-12-27 15:40');
  const projArkeDocs = addDir(projArke, 'docs', '2026-12-27 15:40');
  addFile(projArkeDocs, 'architecture.md', 9620, '2026-12-27 15:40');
  addFile(projArkeDocs, 'todo.md', 2210, '2026-12-26 10:18');
  addFile(projArke, 'outline.md', 3410, '2026-12-25 17:02');
  const projSite = addDir(projects, 'website', '2026-12-15 11:20');
  const projSiteAssets = addDir(projSite, 'assets', '2026-12-15 11:20');
  addFile(projSiteAssets, 'logo.svg', 2410, '2026-12-15 11:20');
  addFile(projSiteAssets, 'banner.png', 184320, '2026-12-14 16:40');
  addFile(projSite, 'index.html', 6210, '2026-12-15 11:20');
  addFile(projSite, 'style.css', 4820, '2026-12-15 11:18');

  const transfer = addDir(demo, 'transfer', '2026-12-31 22:08');
  const transferUploads = addDir(transfer, 'uploads', '2026-12-31 22:05');
  addFile(transferUploads, 'release-v0.1.4.zip', 17825792, '2026-12-31 22:05');
  addFile(transferUploads, 'RFM-Setup-0.1.4.exe', 9648128, '2026-12-31 22:04');
  addFile(transferUploads, 'checksums.txt', 96, '2026-12-31 22:05');
  const transferDownloads = addDir(transfer, 'downloads', '2026-12-31 21:48');
  addFile(transferDownloads, 'data-dump-2026-12-31.tar.gz', 134217728, '2026-12-31 21:48');
  addFile(transferDownloads, 'report-2026-12.pdf', 1843200, '2026-12-30 15:30');
  const transferIncoming = addDir(transfer, 'incoming', '2026-12-31 22:08');
  addFile(transferIncoming, 'archive-part1.7z', 52428800, '2026-12-31 22:06');
  addFile(transferIncoming, 'archive-part2.7z', 50331648, '2026-12-31 22:07');
  addFile(transferIncoming, 'big-backup.tar.rfmpart', 268435456, '2026-12-31 22:08');

  const downloads = addDir(demo, '下载', '2026-12-30 14:22');
  addFile(downloads, 'release-v0.1.4.zip', 17825792, '2026-12-30 14:22');
  addFile(downloads, '会议录屏-2026-12-30.mp4', 85603128, '2026-12-30 19:05');
  addFile(downloads, '设计参考图集.pdf', 6291456, '2026-12-28 10:48');

  const pictures = addDir(demo, '图片', '2026-12-31 16:03');
  const picturesShots = addDir(pictures, '截图', '2026-12-31 16:03');
  addFile(picturesShots, '主界面-1920x1080.png', 428810, '2026-12-31 16:03');
  addFile(picturesShots, '设置页.png', 356240, '2026-12-31 15:48');
  addFile(picturesShots, '连接对话框.png', 281600, '2026-12-30 11:26');
  addFile(pictures, 'banner.png', 734208, '2026-12-22 09:15');
  addFile(pictures, 'logo.svg', 4820, '2026-12-18 17:30');

  const documents = addDir(demo, '文档', '2026-12-30 10:15');
  const documentsWeekly = addDir(documents, '周报', '2026-12-30 10:15');
  addFile(documentsWeekly, '2026-W52.md', 3240, '2026-12-30 10:15');
  addFile(documentsWeekly, '2026-W51.md', 2980, '2026-12-23 10:08');
  addFile(documents, '架构笔记.md', 8120, '2026-12-26 14:50');
  addFile(documents, '运维手册.pdf', 2310144, '2026-12-21 09:32');
  addFile(documents, '需求清单.xlsx', 48128, '2026-12-29 11:14');

  addFile(demo, 'deploy.sh', 2841, '2026-12-29 17:45', MODE_EXEC);
  addFile(demo, 'README.md', 1832, '2026-12-30 11:20');
  addFile(demo, 'server.json', 1240, '2026-12-31 20:10', MODE_PRIVATE);
  addFile(demo, 'release.zip', 17825792, '2026-12-31 18:02');
  addFile(demo, 'notes.txt', 640, '2026-12-30 22:35');
  addFile(demo, '.bashrc', 3771, '2026-12-15 09:12');
  addFile(demo, '.env', 318, '2026-12-31 19:40', MODE_PRIVATE);

  return root;
}
