# Windows 本机双机同步实验

默认目录为 `T:\temp\leo-sync-test`。服务端只监听 `127.0.0.1:7816`。机器 A 使用单独的 NSH 开发版会话、个人设置和凭据，开发端口为 8799。机器 B 是在后台运行的命令行客户端。两台机器都启用了外部文件和附件同步。

## 启动

在仓库根目录打开 PowerShell 7。需要已安装 NSH、Rust 1.98.0 和 Python 3。首次启动前构建开发程序，NSH 的 Rust 依赖需在本机缓存中可用。

```powershell
cargo +1.98.0 build --locked --manifest-path leo-nsh-sync/Cargo.toml
cargo +1.98.0 build --locked --manifest-path ext/leonsh-native/Cargo.toml --example leo-sync
```

启动或重启时依次执行。每个脚本使用独立的 PowerShell 进程，启动后的后台程序可继续运行。

```powershell
pwsh -NoProfile -File scripts/sync-lab/start-server.ps1
pwsh -NoProfile -File scripts/sync-lab/start-machine-b.ps1
pwsh -NoProfile -File scripts/sync-lab/start-machine-a.ps1
```

第一次启动会创建测试工作区、注册两台设备并把示例放在 `machine-a` 中。机器 B 从空目录开始。再次启动会复用原有文件、历史和绑定。设备令牌由 Windows DPAPI 保护，仅供当前 Windows 用户使用。不要发布整个测试目录，数据库中包含文件原文。

## 试用

- 在 A 的 `sync-demo.leo` 中选中「第一章」，修改并保存，查看 `machine-b\chapters.md`。
- 用记事本修改 `machine-b\reply.txt` 并保存，在 A 查看 `@edit reply.txt`。若 A 正在编辑，先保存后等待几秒。
- 修改一处「共享清单」，另一处克隆会同步更新。展开和折叠仍然独立。
- 点击 **Sync → History** 比较并恢复版本。大纲与两个文本文件成组恢复，`images\lion.png` 有独立的历史。
- 若出现问题，查看测试目录内的 `editor.err`、`leo-sync.log`、`leo-sync.err` 和 `leo-nsh-sync.err`。

## 停止

先保存并关闭机器 A 的测试窗口，再运行以下命令停止 B 和服务端。文件和数据库都会保留。

```powershell
pwsh -NoProfile -File scripts/sync-lab/stop-lab.ps1
```
