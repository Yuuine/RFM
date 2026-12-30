# 内嵌 SVG 图标来源

`src/icons/` 下的模板全部取自官方开源图标库，路径数据逐字保留；为适配
GPUI SVG 单色着色与 RFM 的双色工具栏风格，仅把颜色替换为 `{main}` / `{accent}`
占位符（由 `src/assets.rs` 拆成两层叠加），未改动任何几何形状。

`src/icons/material_icons.rs` 由 **Material Icon Theme**（MIT）的部分扁平图标生成：
按原始绘制顺序把同色连续路径拆成单色 `currentColor` 图层并记录原始颜色，由
`src/ui/file_icons.rs` 按文件名 / 扩展名映射，并在 `src/ui/remote.rs`
中逐层叠加渲染，保留原版色彩。未打包未使用的图标（仅内嵌 63 个常用图标：44 个文件类型 + 19 个分类文件夹）。

未匹配分类的普通文件夹使用传统黄色打开文件夹图标：`classic-folder-back.svg` /
`classic-folder-front.svg` 取自 **Microsoft Fluent Emoji**（MIT）的
`Open file folder / Flat`，仅把颜色改为 `currentColor` 占位并在
`src/ui/file_icons.rs` 叠加为双层黄色（后片 `#FFB02E`、前片 `#FCD53F`）；
`.git`、`src`、`docs` 等分类文件夹仍使用 Material Icon Theme 对应图标。

| 文件 | 源图标 | 图标库 | 官方源文件 | 许可 | 分层 |
|---|---|---|---|---|---|
| `toolbar-upload-file.svg` | `upload` (outline) | Tabler Icons | https://github.com/tabler/tabler-icons/blob/main/icons/outline/upload.svg | MIT | `{main}` 托盘，`{accent}` 箭头 |
| `toolbar-upload-folder.svg` | `folder-up` (outline) | Tabler Icons | https://github.com/tabler/tabler-icons/blob/main/icons/outline/folder-up.svg | MIT | `{main}` 文件夹，`{accent}` 箭头 |
| `toolbar-download.svg` | `download` (outline) | Tabler Icons | https://github.com/tabler/tabler-icons/blob/main/icons/outline/download.svg | MIT | `{main}` 托盘，`{accent}` 箭头 |
| `toolbar-rename.svg` | `pencil` (outline) | Tabler Icons | https://github.com/tabler/tabler-icons/blob/main/icons/outline/pencil.svg | MIT | `{main}` 笔身，`{accent}` 笔帽线 |
| `toolbar-delete.svg` | `trash` (outline) | Tabler Icons | https://github.com/tabler/tabler-icons/blob/main/icons/outline/trash.svg | MIT | `{main}` 桶身/盖/提手，`{accent}` 两条内线 |
| `toolbar-paste.svg` | `clipboard` | Bootstrap Icons | https://icons.getbootstrap.com/icons/clipboard/ | MIT | `{main}` 夹板外框，`{accent}` 顶部夹子 |
| `plus-circle.svg` | `plus-circle` | Bootstrap Icons | https://icons.getbootstrap.com/icons/plus-circle/ | MIT | 单色 |
| `chevron-down.svg` | `chevron-down` | Bootstrap Icons | https://icons.getbootstrap.com/icons/chevron-down/ | MIT | 单色 |
| `menu-new-folder.svg` | `folder-plus` | Bootstrap Icons | https://icons.getbootstrap.com/icons/folder-plus/ | MIT | `{main}` 文件夹，`{accent}` 加号 |
| `menu-new-file.svg` | `file-earmark-plus` | Bootstrap Icons | https://icons.getbootstrap.com/icons/file-earmark-plus/ | MIT | `{main}` 文件，`{accent}` 加号 |

选型说明：

- 工具栏 5 个 20 px 图标用 **Tabler Icons**（MIT）：与项目已用的 Lucide 图标同为 24 网格、
  2 px 圆头描边，风格与右键菜单/顶栏一致；其中 `folder-up` 带居中的上传箭头。
- 新建按钮与下拉菜单的 16–18 px 小图标用 **Bootstrap Icons**（MIT）：原生 16 网格，
  在该尺寸下更清晰；其填充轮廓与线框视觉重量接近。
- 也评估了 Lucide（ISC）、Phosphor（MIT）、Fluent System Icons（MIT）：Bootstrap Icons
  缺少「上传文件夹」图标且全部为 16 网格填充形，Tabler/Lucide 的文件夹上传图标更贴合工具栏；
  Fluent 仅少数图标有双色变体，Phosphor 双色为半透明底填充，与设计稿的双色线条不同。

## 许可文本

### Tabler Icons — MIT

Copyright (c) 2020-2026 Paweł Kuna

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

### Bootstrap Icons — MIT

Copyright (c) 2019-2024 The Bootstrap Authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.


### Material Icon Theme — MIT

Source: https://github.com/material-extensions/vscode-material-icon-theme

The MIT License (MIT)
Copyright (c) 2025 Material Extensions

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.


### Microsoft Fluent Emoji — MIT

Source: https://github.com/microsoft/fluentui-emoji

MIT License

Copyright (c) Microsoft Corporation.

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
