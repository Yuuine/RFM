# 内嵌 SVG 图标

RFM 的业务图标全部是编译期静态 SVG，不依赖外链、运行时拼接或 PNG 解码。唯一业务入口是
`src/ui/icons/mod.rs`（模块路径 `crate::ui::icons`）；顶层 `src/icons/` 只提供静态源码数据（`web.rs`、`app.rs`），`src/ui/icons/file.rs` 仅作为 `ui::icons` 内部的多色文件/目录图标实现。

## 统一入口

- `UiIcon`：完整语义变体以 `src/ui/icons/mod.rs` 的 `declare_ui_icons!` 单一声明为准；当前登记 55 个语义名、映射 53 份唯一静态图形，编译期生成枚举、穷尽 SVG 映射与测试清单，没有运行时回退，也不再使用旧图标名或直接引用 `ExtraIcon`/`IconName`。
- `IconSlot`：统一图标槽位，`px()` 返回逻辑边长：`Indicator` 13、`Inline` 14、`Menu` 16、`Toolbar` 17、`Navigation` 18；`Custom(f32)` 仅用于非标准、特殊或随字号缩放的尺寸。
- `icon(UiIcon, IconSlot) -> gpui_kit::component::Icon`：返回已按槽位设置尺寸的图标，颜色未设置时继承父级文本色，调用方用 `.text_color(rgb(theme_token))` 指定现有主题色。
- `entry_icon(EntryKind, name, size) -> Div`：统一的条目图标入口；符号链接使用 `UiIcon::Link` 与主题主色，文件、目录与其他条目委托 `src/ui/icons/file.rs`。
- `app_logo(size) -> Div`：叠放 `src/icons/app.rs` 的三层应用图标。
- `src/ui/components/mod.rs` 导出的统一共享控件使用同一契约：`icon_btn(id, UiIcon, hit_size, IconSlot, color, hover_bg)`、`icon_tile(UiIcon, tile_size, IconSlot, radius, bg, fg)`、`settings_icon_tile(UiIcon)` 与 `SegmentedOption.icon: Option<UiIcon>`。业务页面和共享组件不直接接触 SVG 常量或 `Icon::default`/`data`；GPUI 框架自带控件与 `spinner` 保持原状。

## 语义名称

按用途分组的示例（不是完整名单；完整变体、对应常量与共享关系以 `declare_ui_icons!` 为准）：

- 导航与路径：`Back`、`Forward`、`Up`、`Home`、`SearchScope`、`ChevronDown` 等
- 文件与传输：`NewFile`、`NewFolder`、`UploadFolder`、`Rename`、`Delete`、`Upload`、`Paste`、`FolderOpen`、`Link` 等
- 连接与状态：`Connect`、`Disconnect`、`Server`、`Lock`、`EyeOff`、`Terminal`、`Warning`、`Success` 等
- 界面与窗口：`General`、`Appearance`、`Window`、`Details`、`Close`、`More`、`Minimize`、`Maximize`、`Restore`、`Settings` 等

`General` 与 `Settings` 共用设置图形，`Window` 与 `Maximize` 共用方形图形；其余变体各对应唯一的静态载荷（测试会约束这一点）。`More` 使用 3.4 描边，其余线性图标为 1.75 描边。

## 槽位与用法

| 用例 | 槽位 | 说明 |
|---|---|---|
| 行内状态/计数标记 | `IconSlot::Indicator` | 13 px |
| 行内说明、选择勾选、下拉箭头 | `IconSlot::Inline` | 14 px |
| 菜单项、小型按钮、常规标签页图标 | `IconSlot::Menu` | 16 px |
| 工具栏按钮、设置导航项 | `IconSlot::Toolbar` | 17 px |
| 导航区操作、对话框标题/提示 | `IconSlot::Navigation` | 18 px |
| 自定义或缩放尺寸 | `IconSlot::Custom(px)` | 仅在非标准/特殊/缩放场景使用，例如 `Custom(22.)` |

```rust
use gpui_kit::*;
use crate::sftp::EntryKind;
use crate::ui::icons::{IconSlot, UiIcon, app_logo, entry_icon, icon as render_icon};
use crate::ui::style::palette::{DANGER, TEXT};

let close = render_icon(UiIcon::Close, IconSlot::Menu).text_color(rgb(TEXT));
let warning = render_icon(UiIcon::Warning, IconSlot::Custom(22.)).text_color(rgb(DANGER));

let entry = entry_icon(EntryKind::Symlink, "report.txt", 20.0);
let brand = app_logo(52.0);
```

## 静态资源与显式例外

- `src/icons/web.rs`：静态 SVG 字符串模块，经 `src/assets.rs` 的 `#[path]` 挂载。标准线性图标使用 `24×24` 网格、`fill="none"`、`currentColor` 和圆头/圆角描边（1.75，`More` 为 3.4）；Web 原型未提供的补充图形也在这里以静态路径保存，不在渲染期拼装。
- `src/icons/app.rs`：由 `assets/app-icon.svg` 拆出的蓝、深蓝、白三层静态路径与品牌色，供 `app_logo` 叠放。
- `src/ui/icons/file.rs`：移植自 `playground/src/components/FileIcon.vue` 的文件纸张、折角、字形与分层文件夹/特殊目录标签图标；保留文件名/扩展名识别与分类目录映射，半透明图层在编译期预混合为不透明色。该模块由 `src/ui/icons/mod.rs` 私有挂载并在内部委托 `entry_icon`/`entry_type_label`，业务代码统一经 `ui::icons` 使用，不放在顶层 `src/icons/` 静态数据目录。
- `src/assets.rs` 的 `AppAssets` 仅转发 GPUI Kit 默认组件资源包，不收录 `web.rs`/`app.rs` 的图标。以下属于显式例外，保持现状：
  - 只有 `assets/app-icon.ico` 经 `assets/app-icon.rc` 与 `build.rs` 作为 Windows 图标资源嵌入可执行文件；`assets/app-icon.svg` 是 `playground/` 原型和 `src/icons/app.rs` 分层路径的来源，不通过 rc/build.rs 嵌入。
  - GPUI Kit 框架自带控件、输入框清除/可见性按钮、内置标题栏与 `spinner` 继续使用框架的 `IconName`/默认资源，不迁移到 `UiIcon`，也不复制到 `src/icons/`。
  - `playground/` 内 Vue 组件保留原型自用的图标实现，并经 Vite 使用 `assets/app-icon.svg`；仅用于原型预览，不参与客户端构建。
  - 顶层 `src/icons/` 当前仅保留 `web.rs`、`app.rs` 与本说明；客户端不加载或保留额外第三方模板、生成数据或其他未决资源。

## 新增图标步骤

1. 先确认 `UiIcon` 没有语义相同的现有变体；确需新增时，在 `src/icons/web.rs` 添加静态 `24×24` SVG 常量（`fill="none"`、`stroke="currentColor"`、圆头/圆角描边、默认 1.75），不使用运行时格式字符串和无占位语义的旧模板。
2. 在 `src/ui/icons/mod.rs` 的 `declare_ui_icons!` 列表中增加 `Variant => CONSTANT` 一行；宏会同步生成枚举、穷尽映射和测试清单。保持新载荷唯一（只有 `General`/`Settings` 与 `Window`/`Maximize` 允许共享）；若与旧名称同义，直接复用已有变体而不是增加别名。
3. 在渲染处传入明确的 `IconSlot`，通过 `icon(...).text_color(rgb(theme_token))` 使用现有主题色；共享控件优先扩展 `icon_btn`/`icon_tile`/`settings_icon_tile`，不要在页面散落原始 SVG 或 `Icon::default`。
4. 文件/目录多色图标先查 `src/ui/icons/file.rs` 的扩展名与分类目录映射；符号链接统一走 `entry_icon`。新增多色图形时使用静态 SVG 图层并按现有 `fill_svg!`/缩放宏保持图层顺序和预混合颜色。
5. 若新增或改写的图形来自第三方，核对来源并在“许可与归属”保留对应版权与许可原文，确保声明与 `src/icons/web.rs` 中的实际路径一致。

## 检查方式

- 图标边界静态检查：`powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-icon-constraints.ps1`；脚本自身规则自检使用 `-SelfTest`。脚本扫描 `src/ui/**/*.rs`、`src/app.rs` 与 `src/app/**/*.rs`，仅允许 `src/ui/icons/mod.rs`（统一图标实现，全部规则豁免）、`src/ui/icons/file.rs`（图标构造器与原始 SVG）和 `src/ui/components/spinner.rs`（框架 `IconName`/SVG）越过图标入口约束；业务代码直接调用内部 `file::entry_icon`/`file_icons::entry_icon` 或旧图标入口同样会被拒绝。
- 模块测试：`powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-modules.ps1 -Module ui` 会先运行上述图标边界检查，再执行 `ui::`、`theme::`、`assets::` 相关单测；全量模块与测试归属校验使用 `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-modules.ps1`。图标相关单测覆盖 `src/ui/icons/mod.rs`（SVG 网格/描边、语义映射、共享载荷限制、槽位、入口与 logo 构造）、`src/ui/icons/file.rs`（文件/目录映射与类型标签）、`src/icons/app.rs`（三层 logo 网格与品牌色）和 `src/assets.rs`（框架资源可加载与索引去重）。
- 代码门禁：`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`；发布前运行 `cargo build --release --locked`、`powershell -File scripts/check-exe.ps1 target/release/RFM.exe`，并在界面中按 `playground/` 原型核对颜色、尺寸与对齐。

## 许可与归属

项目自有图标与代码按仓库根目录的 **MIT OR Apache-2.0** 许可分发。

`src/icons/web.rs` 中部分补充图形沿用或改写自 Lucide：其中 `MINIMIZE`（与 Lucide `minus` 路径一致）、`CHEVRON_DOWN`（`chevron-down`）、`FOLDER_OPEN`（`folder-open`）和 `LINK`（`link`）与 `gpui-kit-assets` 1.1.0 内置 Lucide 资源的路径一致；`minus`、`chevron-down`、`link` 属于该依赖 `LICENSE-LUCIDE` 列出的 Feather 衍生图标。`src/ui/icons/file.rs` 复用这些本地路径与 Web 原型字形；GPUI Kit 默认资源包内的图标同样由依赖随附许可覆盖。以下版权与许可文本取自 `gpui-kit-assets` 1.1.0 的 `LICENSE-LUCIDE`（Lucide：https://lucide.dev）：

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The following Lucide icons are derived from the Feather project:

airplay, alert-circle, alert-octagon, alert-triangle, aperture, arrow-down-circle, arrow-down-left, arrow-down-right, arrow-down, arrow-left-circle, arrow-left, arrow-right-circle, arrow-right, arrow-up-circle, arrow-up-left, arrow-up-right, arrow-up, at-sign, calendar, cast, check, chevron-down, chevron-left, chevron-right, chevron-up, chevrons-down, chevrons-left, chevrons-right, chevrons-up, circle, clipboard, clock, code, columns, command, compass, corner-down-left, corner-down-right, corner-left-down, corner-left-up, corner-right-down, corner-right-up, corner-up-left, corner-up-right, crosshair, database, divide-circle, divide-square, dollar-sign, download, external-link, feather, frown, hash, headphones, help-circle, info, italic, key, layout, life-buoy, link-2, link, loader, lock, log-in, log-out, maximize, meh, minimize, minimize-2, minus-circle, minus-square, minus, monitor, moon, more-horizontal, more-vertical, move, music, navigation-2, navigation, octagon, pause-circle, percent, plus-circle, plus-square, plus, power, radio, rss, search, server, share, shopping-bag, sidebar, smartphone, smile, square, table-2, tablet, target, terminal, trash-2, trash, triangle, tv, type, upload, x-circle, x-octagon, x-square, x, zoom-in, zoom-out

The MIT License (MIT) (for the icons listed above)

Copyright (c) 2013-present Cole Bemis

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
