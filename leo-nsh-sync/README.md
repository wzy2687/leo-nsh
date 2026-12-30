# leo-nsh-sync

为少量个人设备提供文件版本存储、工作区清单和变更通知。整个目录是独立的 Cargo 工程，包含共享的 [协议类型](protocol/src/lib.rs)。构建服务端只需要本目录和 Rust 构建环境，无需安装 Leo、NSH 或桌面应用。

服务端只处理字节、相对路径和版本信息。它不解析大纲、不运行脚本，节点冲突由客户端判断。数据保存在本机 SQLite 中，按 SHA-256 去重。数据库内包含文件原文，当前没有端到端加密。

## 启动一个本地测试服务

以下命令在本目录执行。示例使用 Rust 1.98.0。SQLite 随工程一起编译，需要本机的 C 编译工具链。

```powershell
cargo +1.98.0 build --locked
cargo +1.98.0 test --locked --workspace
$service = '.\target\debug\leo-nsh-sync.exe'
$data = Join-Path $HOME 'leo-sync-server-data'
$workspace = (& $service init $data pim | ConvertFrom-Json).workspace_id
$device = & $service register $data $workspace Office-PC | ConvertFrom-Json
$workspace
$device
& $service serve $data 127.0.0.1:7816
```

`init` 为新工作区分配 ID，每个工作区只执行一次。`register` 返回设备 ID 和一次性显示的访问令牌。每台机器单独注册，私下交给该设备使用，并妥善保管。服务端只保存令牌摘要。设备拥有所属工作区的完整读写权限。

服务以前台进程运行，按 Ctrl+C 停止。下次启动只需运行 `serve`。数据目录应位于所有同步目录之外。数据库使用 WAL，备份时先停止服务，再复制整个数据目录。当前保留全部版本和删除记录，尚未自动清理。

使用文件组和恢复功能前请先升级服务端。备份后用新版程序直接打开原数据目录，首次打开会自动增加文件组关联表，已有工作区和令牌继续有效。多文件组用第一条回执的版本号作为 `batch`，成员各自保留 File ID、版本和历史。恢复由客户端读取历史内容并按当前版本提交，服务端不改写旧记录。

### 管理命令

这些命令直接操作服务端的数据目录，不能通过网络注册或撤销设备。

| 命令 | 用途 |
| --- | --- |
| `init DATA_DIR NAME` | 创建一个独立工作区，输出 `workspace_id` |
| `register DATA_DIR WORKSPACE_ID NAME` | 为该工作区添加一台设备，输出 `device_id` 和 `token` |
| `list DATA_DIR` | 列出工作区和设备，包括已撤销的设备，不显示令牌 |
| `revoke DATA_DIR DEVICE_ID` | 撤销单台设备的令牌，保留其提交历史 |
| `serve DATA_DIR [IP:PORT]` | 默认监听 `127.0.0.1:7816`。端口 0 由系统分配，实际地址在启动时输出 |

### 同步大小限制

默认单文件最大 **128 MiB**，同一文件组最多 **256 个文件**、合计最大 **512 MiB**。按原始字节数计算，1 MiB 等于 1,048,576 字节。单文件和组总量同时生效，恰好达到上限可以提交。超限时整组拒绝，已存版本仍然保留。

可选配置文件为 `DATA_DIR/limits.json`，放在 `serve` 指定的服务端数据目录中。以下示例与默认值相同。

```json
{
  "max_file_mib": 128,
  "max_group_mib": 512
}
```

两项均为整数。单文件可设为 1 到 512 MiB，文件组须大于等于单文件上限，最高 1024 MiB。缺少文件或省略某一项时使用相应默认值。字段拼写错误、类型错误或数值越界会阻止服务启动。修改后重启 `serve` 即可，所有工作区共用该配置，无需重新初始化或注册设备。启动输出中的 `limits` 可用于核对实际值。请同时更新客户端，旧客户端仍有自身的大小限制。

### 跨机器连接

默认只监听 `127.0.0.1:7816`。跨机器可以选择 Tailscale 直连或 HTTPS 反向代理。两种模式都需要为每台设备单独执行 `register`，并在该设备上填写自己的令牌。

#### Tailscale 直连

1. 在服务端和客户端启动 Tailscale，确认运行 LeoNSH 的账号可以执行 [`tailscale status --json`](https://tailscale.com/docs/reference/tailscale-cli)。用 `tailscale ip -4` 查看各机的 IPv4 地址。
2. 编辑同一个 `DATA_DIR/limits.json`。下面假设服务端是 `100.64.0.1`，另外两台机器是 `100.64.0.2` 和 `100.64.0.3`。请换成实际地址。若服务端本机也要同步，请像示例一样把它加入白名单。

```json
{
  "listen": "100.64.0.1:7816",
  "allowed_ips": ["100.64.0.1", "100.64.0.2", "100.64.0.3"],
  "max_file_mib": 128,
  "max_group_mib": 512
}
```

3. 启动或重启 `leo-nsh-sync serve DATA_DIR`。所有客户端在 **Settings → Sync → Server address** 填写 `http://100.64.0.1:7816`，点击 **Preview**，核对后再启用。本机客户端也用这个地址，此时服务没有监听回环地址。

服务启动时核对 `listen` 是本机的 Tailscale IPv4。命令行若另传地址，必须与配置一致。禁止监听 `0.0.0.0`、`[::]`、普通局域网或公网地址。客户端对每次新建的 HTTP 直连检查 Tailscale 运行状态、目标设备和系统选择的源地址，检查失败就停止连接。请核对服务器身份和 IP，[该地址段也可能被其他网络使用](https://tailscale.com/docs/concepts/tailscale-ip-addresses)。

- Tailscale 模式必须填写非空的 `allowed_ips`。仅接受逐个列出的 Tailscale IPv4，禁止网段、通配符和主机名。白名单适用于该服务的所有工作区。增删设备或更换地址后需要手动更新并重启服务。
- 服务按 TCP 对端 IP 检查所有同步接口，忽略 `X-Forwarded-For` 等请求头。白名单外返回 HTTP 403。白名单内仍需有效的设备令牌，缺失、错误或已撤销时返回 HTTP 401。令牌决定设备和工作区，白名单不将某个令牌绑定到特定 IP。
- 白名单在 HTTP 层生效。如需限制谁能建立 TCP 连接，请同时在 Tailscale 或主机防火墙中限制来源和端口。移除设备时也应使用 `revoke` 撤销其令牌。

#### HTTPS 反向代理

保留默认回环监听，在服务端主机配置代理。此时服务看到的是本机代理的 IP，远端来源限制应在代理处配置。将客户端填写的服务地址（例如 `https://sync.example.com`）下的 `/v1/` 转发至 `http://127.0.0.1:7816/v1/`。保留 `Authorization` 请求头，禁用事件流缓冲和缓存。不要将设备令牌写入 URL 或请求日志。

新版之间用二进制数据包传输，每个包不超过 2 MiB 加 552 字节，最终提交为 JSON 清单。仅运行新版并使用默认限额时，建议代理允许至少 8 MiB 的请求体，若配置 1024 MiB 的文件组可预留 16 MiB。若仍有旧客户端或升级前未发送完的旧提交，需为 Base64 和 JSON 预留 `4 × ceil(文件组上限字节数 / 3) + 1 MiB`，默认限额下建议 **768 MiB**。按网络带宽及最终整文件校验、落盘耗时设置超时。

## HTTP 协议

每个请求带上 `Authorization: Bearer <token>`。工作区和设备由令牌决定。文件名只作为元数据，服务器不会用客户端上传的路径读写本机文件。

| 接口 | 返回值或用途 |
| --- | --- |
| `GET /v1/identity` | 设备和工作区 ID、当前 `limits`，不返回文件列表 |
| `GET /v1/manifest` | 当前身份、`limits`、`chunk_protocol` 及各文件最新版本，包括删除记录 |
| `GET /v1/history/{file_id}` | 按版本倒序列出文件历史 |
| `GET /v1/revisions/{revision}/chunks` | 指定版本的有序分块清单，旧版本按需补建索引 |
| `POST /v1/chunks/missing` | 请求包含 `ids` 和 `bases`，返回当前工作区缺少的块 ID |
| `POST /v1/chunks/upload` | 校验并暂存一个二进制包，持久化成功后返回 HTTP 204 |
| `POST /v1/chunks/fetch` | 请求为块 ID 数组，返回按请求顺序排列的二进制包 |
| `GET /v1/revisions/{revision}` | 返回指定版本的原始字节，已删除版本和其他工作区的版本返回 404 |
| `POST /v1/commit` | 带预期版本提交一份文件或删除记录，成功返回版本回执 |
| `POST /v1/batch` | 请求为提交对象数组，成功返回同序回执数组。所有成员在一个 SQLite 事务中校验和写入。重复提交必须按原顺序重放整组请求 |
| `GET /v1/groups/{revision}` | 查询该版本所在的同一工作区内的整组回执。独立文件仅返回一条 |
| `GET /v1/events` | SSE 的 `revision` 事件，建立连接时发送当前工作区最新版本号。收到通知或重连后重新获取清单 |

### 分块协议

清单中的 `chunk_protocol = 1` 表示支持[第一版分块协议](protocol/src/chunks.rs)。字段缺失或版本不匹配时，新客户端继续使用旧的整文件接口。两种传输方式共用原版本号、事务和回执。

1. 客户端按内容划分文件。Gear 滚动哈希决定边界，目标块大小 64 KiB，最小 16 KiB，最大 256 KiB，最后一块允许短于 16 KiB。每个块的 ID 为原始字节的 SHA-256 小写十六进制。
2. 上传前按字典序去重查询，每次 `ids` 最多 4096 项，`bases` 最多 256 个原版本号，供服务端为升级前的快照建立索引。每个缺失块只需传一次。下载方从版本清单得到有序的 `{digest, size}` 数组，跳过本地已有的块。
3. 二进制包由 1 到 8 个记录顺序组成。每条记录含 64 字节 ASCII 块 ID、1 字节编码标志、4 字节大端载荷长度和载荷。标志 0 表示原文，1 表示单个 Zstd 帧。发送端仅在压缩后更小时使用 Zstd。接收端限制解压输出大小，逐块验哈希，整包验证通过后才提交到 SQLite。
4. 新版提交携带 `chunks` 有序数组、完整文件 `digest`、`content = null` 和 `delete = false`。空文件使用空数组。删除操作省略 `chunks`。服务端核对块、整文件摘要及原始大小，按原规则原子提交。已经在同一工作区校验过且清单一致的对象可以直接复用。
5. 客户端和服务端重启后重新核对缺失块。暂存块按工作区隔离，不出现在版本清单中，下载接口只提供已提交的块。暂存超过 7 天的块可在后续传输中清理，过期后重新传输。已提交块按偏移引用原有不可变快照，历史保留策略不变。

### 整文件兼容接口

以下请求写入一个零字节文件。

```json
{
  "file_id": "04247b5d-2c07-4a8b-93c0-67864cded011",
  "request_id": "7c68799e-c515-4ce0-9546-393ad0d9b677",
  "path": "notes/empty.txt",
  "expected": 0,
  "digest": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
  "content": "",
  "delete": false
}
```

- 新文件使用新的 UUID 和 `expected = 0`。后续修改或已确认的改名沿用文件 ID，`expected` 填最近读取的**该文件**版本号。版本号由数据库分配，允许不连续。
- `content` 是标准 Base64，`digest` 是原始字节的 SHA-256 小写十六进制。删除时显式指定 `delete = true`、`content = null`、`digest = null` 并保持原路径。恢复时沿用原文件 ID 和删除版本号。
- 每次新操作分配新的 `request_id`。回执丢失时，使用同一设备、同一请求 ID 和完全相同的负载重试。即使其他设备后来又提交了新版本，也能取得原回执。
- HTTP 409 的 `error` 区分 `stale_revision`、`path_taken`、`invalid_delete`、`request_id_reused` 和 `group_required`。已成组文件的后续提交必须包含原组全部成员，允许加入新的文件。版本落后时重新取清单和文件内容，由客户端三方合并后再提交。禁止直接用新版本号重发旧内容。
- 文件在工作区内使用 `/` 分隔的相对路径。服务拒绝越界路径、保留设备名、大小写或 Unicode 规范化冲突和文件与目录重名。删除记录保留名称，防止离线设备将旧副本作为新文件上传。
