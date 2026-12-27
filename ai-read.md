# LeoNSH 接入 AI

LeoNSH 在本机提供读写当前大纲的接口。Skill 指导 AI 助手按需调用随应用发布的 CLI。CLI 执行完命令就退出，无需修改 PATH、安装常驻服务或配置模型密钥。

## 给用户

1. 打开目标大纲，选择 **Help → Connect AI… → Enable & Copy Prompt**。仅打开窗口不会开启连接。
2. 将提示词粘贴给本机 AI 助手。助手会根据安装路径配置 Skill 并核对当前大纲。如果已经安装，可直接选择 **Enable Only**。移动应用目录后，用 **Copy Prompt** 重新生成提示词，让助手更新路径。
3. 自动连接默认关闭。启用后，切换大纲和重启时都会自动连接当前大纲。本机当前账户下能读取连接凭据的程序可以读取和修改当前大纲，包括未保存内容。点击状态栏的 **Disconnect AI** 即可断开并关闭自动连接，已安装的 Skill 会保留。

只想临时共享一份大纲时，保持自动连接关闭，在 Minibuffer 输入 `connect-ai`。切换到其他大纲或退出程序后临时授权失效。

例如，可以让助手「读我选中的节点，把正文整理成三个子节点，保留原文，先不保存」。在界面检查结果，用 **Outline → Undo** 撤销一批修改，或用常规保存命令写入磁盘。

## 给 AI 助手

### 1. 找到 CLI 和模板

以本文件所在目录为根。模板是 `ai/skill/leonsh/SKILL.md`，CLI 按下表定位。不要启动图形主程序来执行 CLI 命令。

| 环境 | 相对路径 |
| --- | --- |
| Windows 绿色版 | `ai/bin/leonsh.exe` |
| Linux | `ai/bin/leonsh` |
| macOS 应用包的 Contents/Resources | `../Helpers/leonsh` |
| 源码目录 | `ext/leonsh-ai/target/debug/leonsh`，Windows 加 `.exe` |

只有开发仓库中缺少 CLI 时，才在仓库根目录执行 `cargo build --locked --manifest-path ext/leonsh-ai/Cargo.toml --bin leonsh`。用 CLI 完整路径运行 `guide` 验证。发布目录文件不全时请用户指定完整安装目录。

### 2. 用户要求安装时，检查并安装一次

Codex 和通用 Agent Skills 使用 `~/.agents/skills/leonsh/SKILL.md`，Claude Code 使用 `~/.claude/skills/leonsh/SKILL.md`。其他工具使用其指定的 Skill 目录。只处理当前工具。未要求安装时也可直接按模板操作。

1. 用 CLI 绝对路径替换模板里的 `{{LEONSH_CLI}}`。保留模板本身。
2. 如果目标文件与填好路径的内容一致，跳过写入。若已有用户定制或目标是链接，先向用户确认。不要通过链接改写应用目录。
3. 需要安装或更新时说明目标位置，创建所需目录，只写入这一份 UTF-8 无 BOM 的 SKILL.md。原地升级后模板未变就不用重装，搬动目录后重新检查。若当前会话未发现新 Skill，可直接按填好的模板操作。

### 3. 验证

运行 `context`，报告实际连接的大纲名和选中节点即可。不要为验证而改内容。若返回 `not_running`，提醒用户打开大纲并在 **Help → Connect AI…** 中开启连接。多个实例用 `instances` 和 `context --pid 数字` 确认。切换大纲后旧版本号失效，请重新核对目标文件。不要读取或展示连接凭据。
