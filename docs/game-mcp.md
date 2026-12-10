# SHDT in-game MCP (Forge server tick telemetry)

## Windows 快速接入

1. 用 Forge 1.20.1 启动带 `shdt-tick-capture` 的服务端；单人游戏需进入世界，才会启动内置服务端。启动前给该进程设置 `SHDT_MCP_DIR`，指向本机已存在的私有目录。每个游戏实例使用不同目录，未设置时不采样。
2. 在仓库运行 `cargo build --locked --release --bin shdt-game-mcp`。在 MCP 客户端选择 stdio，程序指定 `target/release/shdt-game-mcp.exe` 的绝对路径，并在该工具的环境变量里填写同一个 `SHDT_MCP_DIR`。不用参数，也不用端口。
3. 先调用 `shdt_game_status`，再调用 `shdt_server_tick_window`。采样窗口大约一秒；没收到样本、标签过期或明确停服时，不显示 Tick 耗时。狭窄的 Tick 起止测量不是 TPS、客户端 FPS 或 GPU 时间。

此接入不执行游戏命令、不读取世界存档，也不安装或修改现有启动器实例。

Build the local stdio host with `cargo build --locked --release --bin shdt-game-mcp`. Configure your MCP client to run that executable (no arguments), and set its environment variable `SHDT_MCP_DIR` to the **same private, existing, absolute local directory** configured for the Forge tick-capture producer. Use a separate directory per game instance, owned by the current user. Never share write access with untrusted processes. The host does not install the Forge mod, open a network port, run commands, or modify the game. A stdio handshake is not proof a game is running.

Tools (no parameters):

- `shdt_game_status`: reports recorder heartbeat and sample identity (session UUID, monotonic sequence, Unix milliseconds). UUID identifies a server run, not a player.
- `shdt_server_tick_window`: additionally reports completed tick count and arithmetic mean/max tick duration in microseconds for the most recent fresh window. This measures START–END tick work, not TPS, frame/GPU time, or full-system latency. A sample is evidence of recent recorder activity, not proof the process still exists.

`not_configured` = host directory unset; `awaiting` = no published snapshot; `sampled` = valid running heartbeat at most five seconds old; `stale` = older running sample; `stopped` = explicit lifecycle notification; `invalid` = invalid input, schema, future time or linked path; `unavailable` = snapshot could not be opened. No metrics for non-sampled states. No game or world names, coordinates, player identifiers, logs or arbitrary files are returned. Host reads only fixed snapshot.json; maximum 4 KiB. Stdout is reserved for MCP messages.

Local tests: `cargo test --locked --test game_mcp`. Protocol: newline-separated JSON-RPC on stdin/stdout, 64 KiB frame limit. No client-supplied file paths or interactive game controls.
