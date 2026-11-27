# SH-Dev-Tools

山海开发工具。首个工具 `sh-render-profiler` 用 Rust 把 **GPU 渲染计时**和 **Fast Anything (FAT) 的 CPU 热点**放在同一份 Markdown 报告里。适用于已有 GPU timer query、帧时间 CSV 或 GTSH 离屏探针的项目。

## 安装与试用

需要 Rust 1.88+。读取已保存的报告不要求安装 FAT；实时采集需要 PATH 中的 `fast-anything` 或用 `--fat` 指定路径。已对接 FAT 0.8.9 的 `scan --json`。

```powershell
cargo build --release --locked
cargo run --locked -- report --gpu examples/gpu.csv --fat-report examples/fat.json --fps 60
```

## 实际工作流

**已有两份数据**：同一场景分别保存 GTSH 离屏探针的控制台日志和 FAT 的 JSON 输出。也可以只传 GPU 数据。

```powershell
cargo run --locked -- report --gpu current-gpu.csv --baseline before-gpu.csv --fat-report fat.json --fps 60 --out report.md
```

**同一次运行**：用 FAT 启动可分析的 workload。应用可以读取环境变量 `SH_RENDER_GPU_CSV`，把 GPU timer query 的结果写到该路径；程序退出后工具自动生成报告。捕获目录必须是新目录，父目录需已存在。不要在高频渲染循环逐行写盘：先在内存积累样本，测试结束后一次写出。

```powershell
sh-render-profiler profile --capture-dir captures/run-01 --project D:/project -- gradle.bat run
```

FAT 可用 `--duration SECS` 停止长时间工作负载。被强制停止的应用可能来不及写 CSV；这种情况只保存 FAT JSON。工具不将控制台输出当作 GPU 计时，也不注入进程或代替应用创建 GPU 查询。

### GPU CSV

UTF-8。首行为 `scene,metric,kind,ms`，每行一项非负毫秒值。字段不能含逗号；场景名建议带分辨率和质量设置，例如 `Kerr-1600p-Adaptive`。用固定场景、画质、GPU 和采样策略做基线对比。

- `frame`：一次完整 GPU 帧/渲染图计时，用于判断帧预算，不是显示器端到端帧间隔。
- `present` / `display`：应用提交或屏幕换帧的实际间隔（正数毫秒）。
- `pass`：一个阶段的一次原始计时。阶段可能并行或包含，工具不会加总。
- `summary`：上游已汇总的数据，例如批次中位数。不会从这种数据推导逐帧 P95。

GTSH 日志支持克尔的 trace + composite / pilot / base（保留网格尺寸）、白洞 full / reuse、移动 full / layered、原生黑洞单通道样本。一个日志只对应一次测试配置。未识别的行会计数；一个有效指标都没有时，命令返回失败。

报告中的 P95 用 nearest-rank。基线按场景、指标和类型精确匹配。FAT 的占比可能重叠；读回像素或驱动等待也可能排在 CPU 热点里，不要只凭排名判断适合移到 Rust 的计算。

`examples/` 是合成示例，不包含本机日志、配置或凭证。

## 详细分析：帧率、GPU 和显存

`--fps` 是目标帧率，不是测量结果。真实帧率来自应用提交间隔（`present`）或屏幕换帧间隔（`display`）。报告分别显示平均 FPS、P99 帧间隔折算的 1% 尾部 FPS、P95 帧间隔及超预算次数。既不把 GPU 渲染耗时当 FPS，也不把输出提交当作已显示。

### 已有游戏或应用：无需插桩先测帧率与显卡负载

1. 使用 [PresentMon 控制台版](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md) 为目标应用导出 CSV，保留 `Application`、`ProcessID`、`SwapChainAddress`，以及 `MsBetweenPresents`、`MsBetweenDisplayChange` 至少一项。两种间隔分开按 PID 和交换链统计；旧版 CSV 若提供 Dropped，丢帧不计入显示间隔。
2. 在同一测试路线期间采样 NVIDIA 显卡。下面的命令在另一终端运行，开始后进行 30 秒采样。需要 NVIDIA 驱动自带的 [nvidia-smi](https://docs.nvidia.com/deploy/nvidia-smi/index.html)；未支持的计数显示「—」，不会当作 0%。当前未提供 AMD / Intel 设备遥测后端。

```powershell
sh-render-profiler sample --seconds 30 --interval-ms 500 --out telemetry.csv
sh-render-profiler report --presentmon present.csv --pid 1234 --telemetry telemetry.csv --fps 60 --out report.md
```

显卡使用率是设备级 GPU 忙碌时间，显存使用率是已占容量占总容量的比例，二者都包含其它进程，不能作为某个游戏独占资源的读数。显卡对很短尖峰可能来不及采到，应同时查看逐帧数据。采样时间跨度与指标样本数会写入报告；将多份数据合并时应使用同一次测试路线。

### 定位到底是哪个渲染阶段

同时传入 `--gpu FILE`。应用可用 GPU timestamp queries 对阴影、光线追踪、后处理、合成等实际阶段分别打点，并写 `pass` 行。OpenGL 建议用 `GL_TIMESTAMP` 成对打点并检查旧查询是否可读，避免等 GPU 回读造成假卡顿。原始 GPU 阶段按平均耗时排序，保留 P95 和单阶段占目标帧预算的比例。若阶段嵌套或并行，不要把它们相加；GTSH 探针已汇总的 pilot/base 单独排名，不推算 P95。

```powershell
sh-render-profiler report --gpu examples/detailed-gpu.csv --telemetry examples/telemetry.csv --fat-report examples/fat.json
```

`profile` 运行 FAT 时自动采集 NVIDIA 遥测。没有 `nvidia-smi` 时仍可产出已有的 CPU 和渲染统计，并标记遥测缺失。也能独立运行 `report` 汇总 PresentMon、GPU 阶段、FAT 与遥测。

## 开发者附属模组 (Forge 1.20.1)

[`modules/shanhai_dev`](modules/shanhai_dev) 迁入自 [`dishanhai_dev`](https://github.com/dishanhai/dishanhai_dev)，保留原 Git 提交历史。它提供 GTSH 的开发者命令和 GuideME 热重载，与 Rust 渲染分析器独立。

旧仓库只提交了源码和资源，没有 Gradle 构建脚本或 Wrapper。原文档中的构建命令适用于另行配好的 Forge 开发工程；本次迁移未新增独立构建能力。旧仓库提交过的 `bin/` 编译产物保存在历史中，不纳入当前源码目录。
