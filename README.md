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
- `pass`：一个阶段的一次原始计时。阶段可能并行或包含，工具不会加总。
- `summary`：上游已汇总的数据，例如批次中位数。不会从这种数据推导逐帧 P95。

GTSH 日志支持克尔的 trace + composite / pilot / base（保留网格尺寸）、白洞 full / reuse、移动 full / layered、原生黑洞单通道样本。一个日志只对应一次测试配置。未识别的行会计数；一个有效指标都没有时，命令返回失败。

报告中的 P95 用 nearest-rank。基线按场景、指标和类型精确匹配。FAT 的占比可能重叠；读回像素或驱动等待也可能排在 CPU 热点里，不要只凭排名判断适合移到 Rust 的计算。

`examples/` 是合成示例，不包含本机日志、配置或凭证。
