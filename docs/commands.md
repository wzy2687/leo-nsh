# LeoNSH 命令与保存事件速查

按 **Alt + X** 聚焦窗口底部的 Minibuffer，输入命令名的一部分，例如 `clone`、`save` 或 `to_`。用 ↑ ↓ 选择，Tab 补全，Enter 执行，Esc 退出。按 **F1** 查看快捷键。

正文长行可用 **Alt + Z** 切换自动折行，也可以在 **Settings → Editor → Word wrap** 设置。折行只改变显示，不会插入换行符。节点或祖先上的 `@wrap` 和 `@nowrap` 优先于个人设置。

- [用内置命令导出 Markdown](#用内置命令导出-markdown)
- [查找和定制脚本命令](#查找和定制脚本命令)
- [保存事件](#保存事件)
- [内置命令表](#内置命令表)

## 用内置命令导出 Markdown

`to_md` 是随 LeoNSH 提供的 [JavaScript 脚本](../ext/leonsh-native/scripts/to_md.js)，可以直接调用。先保存大纲，再选中书的根节点，例如 `abook`，在 Minibuffer 输入以下命令。

```text
to_md("./abook.md")
```

要在每次保存时自动导出，把下面两行写入 `abook` 的正文。即使保存时选中了另一个节点，导出仍从 `abook` 开始。

```text
@language md
@on-save1 @command to_md("./abook.md")
```

- 根节点标题写入文档开头的 YAML `title`，子节点 `c1`、`c2` 生成一级标题，更深的节点依次降级。
- `<< 专题 >>` 等节定义在正文引用处展开，不再单独生成标题。引用行的缩进会加到展开内容的每个非空行上。若节正文已包含 Markdown 代码围栏，建议把引用顶格写，避免四格缩进让围栏变成代码正文。
- 相对路径按保存目标所在目录和生效的 `@path` 解析。输出内容变化时会覆盖目标文件，请给导出文件单独的路径。
- 如果只想在大纲保存成功后导出，将示例里的 `@on-save1` 改为 `@on-save2`。内置脚本会检查保存结果。

## 查找和定制脚本命令

Minibuffer、正文中的保存指令和命令补全使用同一套脚本查找规则。名称不区分大小写。同名脚本只显示并执行优先级最高的一个。

| 优先级 | 查找位置 | 补全提示中的来源 |
| --- | --- | --- |
| 1 | 当前大纲的 `@settings` 子树 | `This outline / @settings` |
| 2 | `~/leo-nsh/mySettings.leo` 的 `@settings` 子树 | `mySettings.leo` |
| 3 | 应用随附的脚本，如 `to_md` | `Built-in` |

LeoNSH 首次启动时会创建个人设置文件。通过 **Settings → Open mySettings.leo** 可以打开它。LeoNSH 默认不读取 Leo Editor 的 `myLeoSettings.leo`。如需沿用其中的命令或保存钩子，将相应节点复制到新文件的 `@settings` 下，保存后重启 LeoNSH。

为兼容旧大纲，前三处都找不到时，还会查找当前大纲中 `@settings` 之外的 `@command` 节点，提示为 `This outline`。如果旧脚本需要覆盖同名命令，请将它移入当前大纲的 `@settings`。放在 `@ignore` 分支中的命令会被跳过。

例如，要给某一本书定制导出格式，在这本书的大纲中建立下面的结构。将 `@settings` 与 `abook` 放在同一级，避免配置节点被当作书的章节导出。

```text
abook
    c1
    c2
@settings
    @commands
        @command to_md
```

`@commands` 仅用于分组，可以省略。在 `@command to_md` 的正文第一行写 `@language javascript`，下一行起复制[内置脚本](../ext/leonsh-native/scripts/to_md.js)并修改。保留脚本开头的 `// @output script_args[0]`，让授权窗口能显示输出路径。要恢复下一层定义，可重命名该命令或把它移到 `@ignore` 下。

要让所有文档共享定制脚本，请在 [个人设置文件](../README.md#settings-and-themes) 中建立相同的 `@settings` 子树。个人脚本在启动时加载，修改后请保存并重启。当前大纲中的命令修改后立即生效。

### 自定义带参数的命令

创建节点 `@command report` 并在正文写入以下脚本。

```javascript
g.es(script_args[0], p.h, p.numberOfChildren())
```

在 Minibuffer 执行 `report("子节点数")`，或在普通节点正文单独写一行 `@on-save1 @command report("子节点数")`。前者的 `p` 是选中节点，后者的 `p` 是声明指令的节点。脚本通过 `script_args` 或 `args` 读取参数，支持 JSON 字面量和单引号字符串，不执行参数表达式。

## 保存事件

| 事件 | 触发时机 | 普通节点正文示例 |
| --- | --- | --- |
| `save1` | 写入大纲前。脚本抛错会中止写入 | `@on-save1 @command to_md("./abook.md")` |
| `save2` | 尝试写入后，包括失败时 | `@on-save2 if (hook.ok) g.es(hook.fileName)` |

可以把脚本直接写在 `@settings` 下的 `@on-save1` 或 `@on-save2` 节点正文中。个人设置文件中的钩子是全局钩子，当前大纲中的钩子只对该文档生效。钩子节点标题也接受 `@save1` 和 `@save2`，普通节点正文请使用表中的长写法。

**执行顺序**为全局 `save1` → 局部 `save1` → 写入 → 局部 `save2` → 全局 `save2`。同一阶段先运行文档的设置钩子，再运行普通节点的正文指令。命令按名称选一份脚本，钩子则按顺序依次运行。

脚本可以读取 `hook.tag` 和 `hook.fileName`。在 `save2` 中，`hook.ok` 和 `hook.error` 描述主大纲的保存结果，外部文件错误请查看 Log。Python 脚本用 `hook["ok"]` 等字典写法。

首次运行局部钩子前请检查授权对话框。脚本、参数或输出目标变化后需要重新授权。全局钩子只应使用可信脚本。保存个人设置文件自身时跳过保存钩子。

正文指令用 `@command` 指明的命令在本机找不到时，LeoNSH 跳过这一条，在 Log 中提示一次，保存照常进行。引用了个人命令的大纲换一台电脑也能保存。这样的指令在命令出现前不需要授权。不带 `@command` 的写法找不到同名命令时，仍按脚本执行。

## 内置命令表

以下列出 Minibuffer 可补全的内置命令，另附脚本执行命令。可用浏览器或编辑器的查找功能搜索中文用途或英文命令名。

### 文档与外部文件

已有保存路径的大纲从首次未保存的修改起计时，5 秒后自动保存，包括 AI 的修改。切换文件不影响计时。关闭文件标签、关闭主窗口或退出程序时会立即保存。新建大纲和内置示例需要先指定保存路径。

自动保存会运行已授权的保存钩子并同步外部文件。遇到磁盘冲突、待授权脚本、写入失败或保存后钩子再次修改大纲时，自动保存暂停。请查看 Log，然后用 `save` 处理。忽略重新加载提示不会授权覆盖磁盘上的修改。

| 命令 | 用途 | 示例 |
| --- | --- | --- |
| `new-outline` | 新建大纲 | |
| `open-md-examples` | 打开内置的 Markdown 与专业图表示例 | 等同于 Help → Markdown Examples (md-ex.leo) |
| `open` | 打开大纲文件 | `open D:/notes/book.leo` |
| `save` | 保存当前文档 | |
| `save-as` | 另存为，可带路径 | `save-as D:/notes/new.leo` |
| `revert` | 从磁盘重新加载整个大纲，会丢失未保存的修改 | |
| `import-file` | 导入文件，Markdown 使用 `@auto-md` | `import-file D:/notes/a.md` |
| `recursive-import` | 递归导入目录 | `recursive-import D:/notes` |
| `write-at-file-nodes` | 写出所有外部文件节点 | |
| `write-selected-at-file` | 写出所选外部文件节点 | |
| `refresh-from-disk` | 从磁盘刷新所选外部文件节点 | |

### 节点编辑与克隆

| 命令 | 用途 | 示例 |
| --- | --- | --- |
| `insert-node` | 在当前节点之后插入同级节点 | `insert-node c2` |
| `insert-child` | 在当前节点下插入子节点 | `insert-child 第一节` |
| `clone-node` | 创建共享内容的克隆节点 | |
| `delete-node` | 删除当前位置的节点 | |
| `cut-node` | 剪切节点 | |
| `copy-node` | 复制节点 | |
| `paste-node` | 粘贴为独立副本 | |
| `paste-retaining-clones` | 粘贴并保留克隆关系 | |
| `clone-find-all` | 查找并汇集匹配节点的克隆 | `clone-find-all TODO` |
| `undo` | 撤销 | |
| `redo` | 重做 | |

### 结构与排序

| 命令 | 用途 | 示例 |
| --- | --- | --- |
| `move-outline-up` | 上移节点 | |
| `move-outline-down` | 下移节点 | |
| `move-outline-left` | 将节点提升一级 | |
| `move-outline-right` | 将节点移入上一个同级节点 | |
| `promote` | 将所有子节点提升为同级节点 | |
| `demote` | 将后续同级节点降为子节点 | |
| `sort-siblings` | 排序同级节点 | |
| `sort-children` | 排序子节点 | |
| `hoist` | 聚焦当前子树 | |
| `dehoist` | 退出一层子树聚焦 | |
| `chapter-select` | 切换章节，main 返回主大纲 | `chapter-select main` |

### 标记

| 命令 | 用途 |
| --- | --- |
| `toggle-mark` | 切换当前节点的标记 |
| `mark-subheads` | 标记所有后代节点 |
| `mark-changed-items` | 标记所有已修改的节点 |
| `unmark-all` | 清除所有标记 |

### 展开与折叠

| 命令 | 用途 |
| --- | --- |
| `expand-all` | 展开全部节点 |
| `expand-all-subheads` | 展开当前节点下的子树 |
| `contract-all` | 折叠全部节点 |
| `contract-all-other-nodes` | 折叠除当前路径外的节点 |
| `expand-to-level-1` | 展开到第 1 层 |
| `expand-to-level-2` | 展开到第 2 层 |
| `expand-to-level-3` | 展开到第 3 层 |
| `contract-or-go-left` | 折叠当前节点，或转到父节点 |
| `expand-and-go-right` | 展开当前节点，或转到第一个子节点 |

### 导航

| 命令 | 用途 |
| --- | --- |
| `goto-next-visible` | 下一个可见节点 |
| `goto-prev-visible` | 上一个可见节点 |
| `goto-next-marked` | 下一个有标记的节点 |
| `goto-next-changed` | 下一个已修改的节点 |
| `goto-next-clone` | 当前节点的下一个克隆位置 |
| `goto-first-node` | 第一个节点 |
| `goto-last-node` | 最后一个可见节点 |

### 界面与脚本

| 命令 | 用途 |
| --- | --- |
| `show-settings` | 打开设置窗口，也可输入 `settings` |
| `sync-status` | 打开左下角 Sync 面板，查看连接、文件版本和冲突。文件旁的 **History** 可[比较和恢复版本](sync.md#版本历史删除与恢复) |
| `sync-now` | 对已启用的工作区手动执行一轮双向同步。未启用时仅显示 [配置入口](sync.md) |
| `show-ai-setup` | 打开 **Help → Connect AI…**，可复制离线安装提示词，或启用自动连接。参阅 [AI 接入说明](../ai-read.md) 和 [Leo 文件操作指南](ai-leo.md)。在终端执行 `leonsh guide` 可离线查看指南 |
| `connect-ai` | 自动连接关闭时，临时允许本机 CLI 读写当前大纲，切换大纲或退出后失效 |
| `disconnect-ai` | 断开本机 CLI 连接并关闭自动连接，保留已安装的 Skill |
| `toggle-dark-mode` | 切换深色与浅色模式 |
| `open-url` | 打开节点中的 `@url` 或第一个网页链接 |
| `toggle-active-pane` | 切换大纲和正文焦点 |
| `script-button` | 将所选节点固定到脚本按钮栏 |

### 可执行但未列入补全

| 命令 | 用途 |
| --- | --- |
| `execute-script` | 运行当前节点的脚本，也可输入 `run-script`。仅运行可信脚本。 |
