# LeoNSH 开发约定

开发新功能或修复问题前，先查阅 Leo Editor 中对应的 Python 源码，了解原版行为和边界条件，再修改 LeoNSH。涉及兼容性的改动，优先按原版行为验证。

- 本机 Leo Editor 源码根目录为 `T:\BaiduNetdiskWorkspace\sw\uv_leo_editor`
- 核心模块位于 `leo\core\`，可从以下文件入手
  - `leoNodes.py` 处理节点、GNX 和克隆
  - `leoCommands.py` 实现编辑器核心命令
  - `leoFileCommands.py` 处理 `.leo` 文件读写
  - `leoAtFile.py` 处理 `@file`、`@clean` 等外部文件读写

## 提交与发布

每次修改完成后，执行相关检查并自动创建本地 Git 提交。只提交本次任务的改动。仅在用户明确要求时推送到远端或生成发布包。
