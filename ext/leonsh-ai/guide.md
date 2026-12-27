# LeoNSH 本机命令行

## 离线新建大纲

`leonsh create 路径.leo` 创建一个以文件名为标题的节点。用 `leonsh create 路径.leo --stdin` 从标准输入接收 UTF-8 JSON 节点树。两种形式都支持 `.leo` 和 `.leojs`，无需启动或连接 LeoNSH。

例如，运行 `leonsh create abook.leo --stdin` 并传入以下 JSON。

```json
{
  "headline": "abook",
  "body": "@language md\n这是前言。\n",
  "children": [
    {"headline": "c1", "children": [{"headline": "第一节", "body": "正文"}]},
    {"headline": "c2"}
  ]
}
```

- 多个顶层节点使用非空 JSON 数组。每个节点必须有单行 `headline`，可选 `body` 和 `children`。输入上限 2 MiB。CLI 为每个节点分配 UUID v4，不接受自定义 GNX 或克隆引用。
- 父目录必须存在。只写指定的新文件，不读取个人设置，不执行脚本或保存钩子，也不读写节点引用的外部文件。
- 成功返回 `ok`、`created`、`path`、`nodeCount` 和 `rootGnxs`。目标已存在时返回 `file_exists`，保留原件。切勿先删除原件重试。

## 在线编辑

在 LeoNSH 选择 Help → Connect AI… → Enable & Copy Prompt，将提示词粘贴给本机 AI 助手。启用后，切换大纲和重启都会自动连接当前大纲。切换后请重新运行 `context` 核对文件和节点，重新读取目标内容，旧版本号不能沿用。状态栏的 Disconnect AI 会关闭自动连接。所有在线命令输出一行 JSON。可加 `--pid 数字` 指定实例。

| 命令 | 用途 |
| --- | --- |
| `instances` | 列出已开启连接的进程 ID |
| `context` | 核对当前文件、选中节点、revision 和未保存状态 changed |
| `tree [POS]` | 按大纲顺序列出所有标题，或仅列出 POS 子树（含根） |
| `search "关键词"` | 搜索标题和正文，忽略大小写 |
| `read POS` | 读取节点正文和语言 |
| `select POS --revision REV` | 在编辑器展开并定位 |
| `apply --stdin` | 从标准输入读取 UTF-8 JSON，一批修改对应一次大纲撤销 |
| `save --revision REV` | 用户要求时，将当前大纲的全部未保存修改写回原文件 |

tree 和 search 默认每页 100 行，支持 `--limit 1..500` 和 `--offset 0`。nextOffset 非空时可继续。pos 如 `0/1` 表示第一个顶层节点的第二个子节点。克隆的各个位置共享 gnx、正文、标题和子树。

apply 输入示例，请替换为 read 返回的实际值。每批 1 到 100 项，请求上限 2 MiB。

```json
{"revision":"REV","edits":[
  {"op":"rename","pos":"0","gnx":"GNX","headline":"读书笔记"},
  {"op":"set-body","pos":"0","gnx":"GNX","body":"@language md\n正文\n"},
  {"op":"insert","pos":"0","gnx":"GNX","headline":"附录","body":"新子节点"}
]}
```

每项都要带 pos 和 gnx。insert 追加到指定父节点末尾。clone 紧跟原节点创建克隆，delete 删除指定位置，move 还需 direction（up/down/left/right）。clone、delete、move 会移动位置，只允许放在最后一项。任何一项失败都不应用。成功后重新读取，不能沿用旧位置或旧版本。

apply 更新界面并标为未保存。save 不接受路径，仅支持已有且磁盘版本未变的普通大纲。含保存钩子、外部文件、个人设置或需要另存时，请在界面检查并手动保存。

not_running 表示尚未连接。ambiguous_instance 时用 instances 和 --pid 核对。user_busy 时等用户完成编辑。stale_revision 或 wrong_node 时先重读再重新判断。超时或连接中断时先核对结果，切勿盲目重试。
