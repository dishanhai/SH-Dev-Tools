# SHDT 游戏 MCP 验收（Forge 1.20.1 / 47.4.16）

这里只验 `shdt_game_status` 和 `shdt_server_tick_window`。MCP 不启动游戏、不读取存档、不发命令、不新增网络监听端口，也不需要改 Codex 或工作区能力。下列命令均由验收操作者在自己的隔离环境中执行。

## 启动前

- 选 Java 17、Forge 1.20.1/47.4.16 及已构建的 `shdt-tick-capture` JAR、`shdt-game-mcp` 可执行文件。记录二者 SHA‑256 和源码提交；SHA 只能识别文件，不能单独证明构建来自某次提交。
- 新建隔离游戏配置、临时测试世界，以及两个互不包含的私有目录：`mcp-live`（由本次测试游戏写）和 `evidence`（由验收脚本写）。不要用现有存档、现有模组目录、长期环境变量或共享可写目录。
- 只为本次游戏启动进程设置 `SHDT_MCP_DIR`，指向已存在的 `mcp-live`。测试脚本自动为它自己的 stdio 子进程提供同一个目录。不要使用 `setx` 或改全局 MCP 设置。
- 首选已获授权的离线集成客户端入口，游戏目录新建，仅放入上面的 SHDT JAR，新建可丢弃的单人测试世界。不要连接账户、服务器、LAN、通用启动器存档或个人配置。只有已由操作者接受 EULA 的隔离专服才走专服流程，且只绑定 loopback 并关掉 RCON、查询和远端接入。不同游戏进程不可共用 `mcp-live`。

## 真游戏取证

先用下面的 PowerShell 变量指定本次隔离测试的文件和目录：

```powershell
$Mcp = '<绝对路径>\shdt-game-mcp.exe'
$Snap = '<隔离测试目录>\mcp-live'
$Evidence = '<隔离测试目录>\evidence'
$Log = '<隔离游戏目录>\logs\latest.log'
$Mode = 'integrated'   # 专服改用 dedicated
```

| 步骤 | 操作 | 通过判定 |
|---|---|---|
| 启动前 | 在空隔离目录运行下文 `controls` | `awaiting`；没配置环境的另一个实例为 `not_configured`，不误报正在运行 |
| 启动 | 正常启动隔离专服或进入集成测试世界，然后取证 `active` | 同一 UUID，至少 3 个不同且递增的 seq，两个工具均为 `sampled`；仅窗口工具返回正的完成 Tick 数与范围内的 μs 统计 |
| 暂停 | 离线单人按 Esc 保持暂停，再取证 `paused` | 需有实际暂停日志；同一 UUID、至少 3 个递增 seq，仍为 `sampled`，但 `tick_count=0` 且两个时长均为 `null` |
| 恢复 | 退出暂停菜单，再取证 `resumed` | 同一 UUID，至少 3 个新窗口恢复正的完成 Tick 数 |
| 正常停止 | 专服从本机控制台正常停止；集成端退回标题，不改存档设置，再取证 `stopped` | 真游戏正常停止日志；同一 UUID、更新的 seq，两个工具返回 `stopped`，不带 Tick 指标 |
| 重开测试世界 | 在同一个离线集成客户端重新打开同一个可丢弃测试世界，再取证 `restarted` | 不同于前一次正常停止的 UUID；新 UUID 内至少 3 个不同且递增的 seq，窗口恢复正的完成 Tick 数。新 UUID 的 seq 不与旧 UUID 比较 |
| 损坏／过期 | 在独立负控目录复制早前捕获的运行样本，保持原始时间戳等至过期，再单独写截断文件 | `stale` / `invalid` 均不带指标。不修改游戏活动快照，不故意损坏游戏进程 |

```powershell
py -3 -B tests/shdt_game_acceptance.py --mcp $Mcp --out $Evidence observe active --game $Mode --snapshot-dir $Snap --game-log $Log
# 进入并退出真实单人暂停时，分别把 active 改为 paused 和 resumed。退出到标题后改为 stopped，重开测试世界后改为 restarted。
# 从 evidence 选择本次真实 active/resumed 捕获的最后一份 snapshot JSON。
py -3 -B tests/shdt_game_acceptance.py --mcp $Mcp --out $Evidence controls --from-running '<同一证据目录>\snapshot-active-....json'
```

专服取证不等于集成客户端暂停：专服通过启动和正常停止也不能给暂停打勾。真正的运行进程冻结与复制样本老化也是两个不同场景；若另有授权在可丢弃测试进程上复测进程冻结，可用 `observe stale`，和复制 Negative Control 分开记。不需要强停正在使用的实例。

证据记录两条 MCP 调用及结果、样本时钟、UUID/seq、主机 SHA 和指定游戏日志的版本／阶段标记及尾部 SHA。证据不复制玩家名、世界名、聊天或日志正文。日志本身仅保留在隔离环境。启动未完成、游戏版本不符、日志缺失或状态不符都不是通过。实际游戏状态还须由操作者确认；仅凭一份 JSON 文件或握手不能证明运行来源。

## 无 Forge 的预验收

以下两项是**合成/独立组件验收**，不能替代上述真游戏证据。第一条运行实际 stdio host 的默认关闭、空目录、有效活动窗口、零 Tick、正常停止、损坏及自然过期输入，也检查仅公布两个无参只读工具、拒绝额外参数和不存在的工具。第二条重新编译未修改的生产 Java 发布器并用独立驱动测试，不运行 Gradle 或游戏，不使用真实存档。

```powershell
py -3 -B tests/shdt_game_acceptance.py --mcp $Mcp --out $Evidence controls

$Classes = Join-Path $Evidence 'compiled-java-fixture'
New-Item -ItemType Directory -Path $Classes | Out-Null
javac --release 17 -d $Classes modules/tick-capture/src/main/java/com/dishanhai/shdt/tick/McpTickWindow.java tests/fixtures/McpPublisherAcceptanceFixture.java
py -3 -B tests/shdt_java_publisher_acceptance.py --java (Get-Command java).Source --classes $Classes --mcp $Mcp --out $Evidence
```

窗口测的是服务器 Tick START–END 所做工作，不是 TPS、客户端 FPS、GPU 帧时间或端到端延迟。

## Windows 集成夹具启动

仅当已有授权、使用占位身份的离线 Forge 启动参数可用时，才使用下面的准备脚本。`forge.args` 必须来自独立测试夹具，不能来自个人启动器配置。准备脚本只生成隔离参数，不启动游戏。

```powershell
# 使用新的绝对路径；不要使用个人游戏目录。
$Root = '<本机测试根目录>\shdt-mcp-client-accept-run1'
$Game = Join-Path $Root 'game'
$Snap = Join-Path $Root 'mcp-live'
$Evidence = Join-Path $Root 'evidence'
New-Item -ItemType Directory -Path "$Game\mods", $Snap, $Evidence | Out-Null
Copy-Item -LiteralPath '<已验证的 SHDT tick-capture JAR>' -Destination "$Game\mods\"
py -3 -B tests/prepare_shdt_forge_client.py --template '<已授权的离线夹具>\forge.args' --game $Game
# 在临时 PowerShell 中启动，关闭此 PowerShell 后不会保留环境设置。
$env:SHDT_MCP_DIR = $Snap
$env:TMP = Join-Path $Game 'runtime-tmp'
$env:TEMP = $env:TMP
Remove-Item Env:JAVA_TOOL_OPTIONS, Env:_JAVA_OPTIONS, Env:JDK_JAVA_OPTIONS -ErrorAction SilentlyContinue
Start-Process -FilePath (Get-Command java).Source -ArgumentList '@forge.args' -WorkingDirectory $Game -RedirectStandardOutput "$Evidence\client.stdout.log" -RedirectStandardError "$Evidence\client.stderr.log"
```

主菜单用 `observe awaiting`，然后新建独立的创造模式超平坦世界，关闭结构生成，避免测试角色死亡干扰暂停步骤。不要开放局域网。完成取证后保存并退到标题，点击“退出游戏”，确认本次 JVM 已退出。重新打开该测试世界，或打开第二个独立测试世界，都应建立新的集成服务端 UUID。
