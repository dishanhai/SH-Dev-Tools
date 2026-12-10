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

## 瞬时掉帧探针（Forge 1.20.1）

给客户端安装 tick-capture JAR，并在启动器的 **JVM 参数**加入 `-Dshdt.frameCapture=C:/captures/frames.csv`（使用未存在的文件）。进入世界后每帧记录一次，正常退出游戏时写出 CSV。无需开服或使用命令；未启用时不采集。每次最多 120,000 帧，退出世界至下次进入之间的间隔不计入掉帧。帧循环不写盘、不抓屏，也不逐帧抓 CPU 栈。

```powershell
sh-render-profiler low-frames --frames C:/captures/frames.csv --fps 60 --context 3 --limit 20 --out low-frames.md
sh-render-profiler low-frames --frames lifter-gpu.csv.stages.csv --fps 60 --out starlifter-low-frames.md
```

同时检查绝对帧预算与局部突刺：后者要求当帧至少为此前中位耗时的 2 倍且多 4 ms，即使仍在目标帧预算内也可记录。报告给出 1% / 0.1% low、P95/P99、最长连续超预算帧以及突刺前后的帧和已采集阶段。原始客户端 CSV 的单调时间及起始 Unix 毫秒可用于与 GC 日志和服务器 tick 对齐。帧率以渲染起点间隔估算，不是屏幕实际呈现；屏幕实际帧率仍用 PresentMon。GTSH 渲染阶段默认并非每帧采样，空白表示没采到，不等于 0 ms。


## Minecraft 服务端逐 tick 捕获（Forge 1.20.1）

只在服务端安装 `shdt-tick-capture-forge-1.20.1-0.1.0.jar`（单人游戏安装在客户端即可捕获内置服务器）。它不依赖 GTSH、GuideME 或传统开发模组。

- `/shdt ticks start`：记录 60 秒，运行中超过 50 ms 的 tick 开始采样服务器线程栈。
- `/shdt ticks start 40 90`：把栈采样阈值设为 40 ms，录 90 秒。最多 1 小时；数学上的 20 TPS 预算仍为 50 ms，不随采样阈值变化。
- `/shdt ticks status`、`/shdt ticks stop`：查看状态和目录、结束录制。命令需要 2 级权限。
- 原始文件在游戏目录下的 `captures/shdt/`，包含全部完成 tick 的事件窗口时长、超阈值的栈采样和丢失记录数。线程栈在后台按约 10 ms 的轮询检查，单个慢 tick 最多采 8 次。很短的超预算 tick 可能结束于两次采样之间，但仍会记录时长。挂住的 tick 可以只有栈，没有完成时间；报告只显示已观测的下限。
- `profile` 会向子进程提供 `SH_TICK_JSONL`。装有采集模组时，服务器启动后自动采集首个 120 秒，并将结果加入同一份报告；也可以单独导入以前的 JSONL。若没有装模组，原来的性能采样不受影响。

```powershell
gradle -p modules/tick-capture build
sh-render-profiler report --ticks examples/ticks.jsonl --out tick-report.md
```

Gradle 8.8 / Java 17 构建产物在 `modules/tick-capture/build/libs/`。这里测的是 Forge START/END 两个服务端 tick 事件之间的时长，并不等于 TPS、客户端帧时或单个模组独占时间。栈是卡顿期间的采样，完整原始数据留在文件里，不上传。

## 客户端渲染故障捕获（Forge 1.20.1，独立模组）

安装 `shdt-render-issues-forge-1.20.1-0.1.0.jar`。在游戏中看到任何渲染异常，按 **Ctrl+F9** 先保存第 0、2、4 帧的原尺寸 PNG，之后才打开标记界面，避免菜单盖住故障。可跳过标记，之后用 **Ctrl+F10** 编辑本次游戏最近一笔。两个键都可在控制设置的「SHDT 渲染故障捕获」修改。

每次输出到游戏目录的 `captures/shdt-render-issues/`，包含三张 PNG 与 `issue.json`（故障类型、备注、逐帧视角、坐标、维度、FOV、GUI 缩放、像素尺寸、相关渲染模组及版本）。内置类型有摩尔纹、像素化、锯齿、闪烁、模糊、拖影、穿模或遮挡、深度冲突、缺材质或黑块、光照或颜色异常、接缝；可填自定义名称，不要求先分类。修改标签只更新 JSON，不重写现场 PNG。它捕获 Minecraft 的主渲染目标，不包括系统缩放、显示器产生的纹理或最终只画在外部窗口上的覆盖层。需要记录屏幕自身的摩尔纹时，可和实拍对照。不会自动分类、不生成 FPS/耗时成绩、不写入 tick/性能报告、不上传；分享记录前先看截图、聊天和坐标是否需要遮盖。

```powershell
gradle -p modules/render-issues build
```

Gradle 8.8 / Java 17 构建产物在 `modules/render-issues/build/libs/`；不安装服务器 tick 模组也能使用。

## Resource stress (Windows)

Run a fresh baseline first, then repeat the same workload in a new capture directory
with one constraint at a time. You can combine limits after measuring each separately.

```powershell
sh-render-profiler stress --capture-dir captures/baseline --seconds 45 -- java -jar bench.jar
sh-render-profiler stress --capture-dir captures/low-memory --seconds 45 --memory-mib 2048 -- java -jar bench.jar
sh-render-profiler stress --capture-dir captures/cpu-capped --seconds 45 --cpu-percent 10 -- java -jar bench.jar
sh-render-profiler stress --capture-dir captures/cpu-busy --seconds 45 --cpu-workers 8 -- java -jar bench.jar
sh-render-profiler stress --capture-dir captures/gpu-busy --seconds 45 --gpu-duty 70 -- java -jar bench.jar
```

- The memory limit caps committed memory for the target process tree, including the
  small launch wrapper, not physical RAM or the JVM heap alone. Check the peak
  commit, workload log and exit status. A crash or missing frames is not itself
  evidence of an OOM; allocations that the workload handles internally may not log.
- The Windows CPU hard cap applies to the target job as a fraction of machine CPU
  capacity. CPU contention workers are outside the target job. Set their count
  no higher than the logical CPU count available to the runner.
- GPU duty paces a D3D11 hardware compute worker on the high-performance adapter.
  It does not enforce a per-process GPU cap, reserve VRAM, or promise a device
  utilization percentage. Check the adapter in `gpu-load.log`; compare device
  utilization and VRAM in `telemetry.csv` (NVIDIA devices with `nvidia-smi`).
- The runner stops its target and helper process trees when the time limit is
  reached. Use a disposable game save. The workload can export GPU timings to
  `SH_RENDER_GPU_CSV` and Forge tick data to `SH_TICK_JSONL`. For displayed-frame
  cadence, run PresentMon separately and pass its finished CSV as
  `--presentmon FILE`. Supply `--presentmon-pid PID` if the game is a launcher
  descendant rather than the PID in `workload-pid.txt`. Without frame or tick
  data, the report does not attribute stutter.

## 动效与前端质量审计

`motion` 分析同一次采集中的操作窗口、采样节奏、可见属性变化及自动检查。它不安装探针或向应用注入代码，输入由应用/测试适配器导出。低帧定位继续使用 `low-frames`，显示器实际换帧继续使用 PresentMon，各数据源不可互相替代。

```powershell
cargo run --locked -- motion --events examples/motion.jsonl --fps 60 --gate complete
sh-render-profiler motion --events capture.jsonl --fps 120 --out motion.md --json-out motion-report.json
sh-render-profiler report --gpu gpu.csv --ticks ticks.jsonl --motion-events capture.jsonl --out report.md
sh-render-profiler profile --capture-dir captures/run-02 --fps 120 --project D:/project -- workload.exe
```

- `examples/motion.jsonl` 是合成夹具；`mode: fixture` 与实机采集 `mode: runtime` 在报告中明确分开。夹具可测试检测器，不得作为性能基线。
- `profile` 将捕获目录的 `motion.jsonl` 路径通过 `SH_MOTION_JSONL` 传给工作负载；适配器自行决定是否写入。若存在有效文件，汇总报告附上动效章节。其 `--fps` 应显式指定与场景匹配的目标，不是用户显示器检测结果。
- `--gate fail` 在明确的自动断言失败，或明确观察到应静止区域发生变化时返回非零。`--gate complete` 另外要求用例清单、已执行的计划用例、实际测试的必需断言、完整采样以及预期运动可观测；缺失或跳过不算通过。门禁失败仍保留已指定的报告。性能候选不自动阻断，请先在同一机器和设置下建立可重复的基线。
- 自动质量检查由适配器提供实测结果，例如点击命中、焦点恢复、弹层裁切、键盘操作、减少动态效果。报告区分已执行用例、已检查项、失败和缺失；不把这份清单当作全项目覆盖率，也不替代深浅主题/屏幕尺寸适配、视觉节奏、清晰度等人工验收。

### JSONL 导出协议

首行声明 `{"schema":"shdt.motion.v1","clock":"capture-relative-monotonic","source":"pixelsky-electron","mode":"runtime","sample_kind":"callback"}`。采样种类为 `callback`（默认）、`app-frame-start` 或 `display`，须如实标注。各行的 `t_ms` 在同一采集时钟下单调非递减，可为小数。不拼接不同时间原点、PID 或交换链的原始时间，不使用墙钟猜测相对偏移。`report` 可并列展示各数据源，但不会按时间交叉归因。

| `event` | 字段 | 语义 |
| --- | --- | --- |
| `plan` | `case, checks[]` | 一个用例名称及需要完成的断言名；一次声明即可。 |
| `begin` | `id, case, expected` | 开始一段独立窗口；`id` 不重复，`expected` 为 `motion` 或 `static`。 |
| `sample` | `id, progress?` | 采样点；`progress` 是实际观察到的归一化属性，例如可见区域宽度或不透明度，取值 0–1，不应按时间推算。缺失时仍可分析帧间隔，但不能验收视觉变化。 |
| `gap` | `id` | 源已知有丢采样/溢出，放在缺口处。发现缺失后必须保留该不确定性；不会把跨缺口间隔当成卡顿。 |
| `end` | `id` | 完成采样窗口；超时或崩溃没有获得结尾时不造结束标记。 |
| `check` | `id, check, status` | 断言名及 `pass`、`fail` 或 `skip`；可在结束后检查最终状态。 |

适配器应在采样开始前注册窗口、仅在有意观察的范围内取样，结束/反转时停止采旧窗口且刷新内存缓冲；不在每帧读写磁盘。运行时长和无采样首尾区间与已观察帧间隔分开报告。暂定规则：瞬时停顿是活动窗口里达到两倍目标帧时，或达到此前 8–31 个连续间隔的中位数两倍且多 4 ms；局部冻结候选需要采样仍连续、属性变化不超过归一化 0.001，持续至少 80 ms 且至少四个目标帧时。预期静止窗口不判停顿/冻结。选定属性只代表那个区域，内置缓动、刻意停顿、遮挡或采样开销也可产生候选，不能单凭阈值认定故障。

### GTSH 历史帧间隔回放

```powershell
python examples/replay_gtsh.py prior-frames.csv gtsh-motion.jsonl --case observatory.orbit --expected motion
sh-render-profiler motion --events gtsh-motion.jsonl --fps 120
```

转换器仅接收单场景、帧号连续的历史 `FrameStartInterval`，累计真实的应用帧间隔，不引入 Unix 时间，也不补造画面、显示器换帧、局部属性或测试断言。输出会保留可用节奏统计，视觉验收仍为不确定。应用的离屏渲染、真实已显示的帧和应用帧启动是三类证据。
