#![cfg(windows)]

use std::{
    fs::{self, File},
    hint::black_box,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const MIB: usize = 1024 * 1024;

pub fn run(items: &[String]) -> Result<(), String> {
    let split = items
        .iter()
        .position(|s| s == "--")
        .ok_or("stress needs -- COMMAND")?;
    let command = &items[split + 1..];
    if command.is_empty() {
        return Err("stress needs -- COMMAND".into());
    }
    let opts = super::arguments(
        &items[..split],
        &[
            "--capture-dir",
            "--seconds",
            "--memory-mib",
            "--cpu-percent",
            "--cpu-workers",
            "--gpu-duty",
            "--nvidia-smi",
            "--interval-ms",
            "--presentmon",
            "--presentmon-pid",
        ],
    )?;
    let dir = opts
        .get("--capture-dir")
        .ok_or("stress needs --capture-dir NEW_DIR")?;
    let seconds = number(opts.get("--seconds"), "--seconds", 1, 3600)?.unwrap_or(60);
    let mem = number(
        opts.get("--memory-mib"),
        "--memory-mib",
        32,
        (usize::MAX / MIB).min(u32::MAX as usize) as u32,
    )?;
    let percent = number(opts.get("--cpu-percent"), "--cpu-percent", 1, 100)?;
    let cores = thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let workers = number(opts.get("--cpu-workers"), "--cpu-workers", 1, cores)?.unwrap_or(0);
    let duty = number(opts.get("--gpu-duty"), "--gpu-duty", 1, 100)?;
    let interval = super::interval(opts.get("--interval-ms"))?;
    let sensor = super::sensor_exe(&opts);
    let pid = number(
        opts.get("--presentmon-pid"),
        "--presentmon-pid",
        1,
        u32::MAX,
    )?;
    if pid.is_some() && !opts.contains_key("--presentmon") {
        return Err("--presentmon-pid requires --presentmon".into());
    }
    let settings = Scenario {
        seconds,
        memory_mib: mem,
        cpu_percent: percent,
        workers,
        duty,
        interval,
        sensor,
        presentmon: opts.get("--presentmon").map(PathBuf::from),
        presentmon_pid: pid,
    };
    execute(Path::new(dir), command, settings)
}

struct Scenario {
    seconds: u32,
    memory_mib: Option<u32>,
    cpu_percent: Option<u32>,
    workers: u32,
    duty: Option<u32>,
    interval: Duration,
    sensor: String,
    presentmon: Option<PathBuf>,
    presentmon_pid: Option<u32>,
}

fn number(raw: Option<&String>, name: &str, min: u32, max: u32) -> Result<Option<u32>, String> {
    raw.map(|s| {
        s.parse::<u32>()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("{name} must be in {min}..={max}"))
    })
    .transpose()
}

fn execute(dir: &Path, command: &[String], settings: Scenario) -> Result<(), String> {
    use std::fmt::Write as _;
    fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
    let mut target = Managed::new(settings.memory_mib, settings.cpu_percent)?;
    let mut cpu = Managed::new(None, None)?;
    let mut gpu = Managed::new(None, None)?;
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut helpers = Vec::new();
    let sampler = super::telemetry::Sampler::start(
        dir.join("telemetry.csv"),
        settings.sensor,
        settings.interval,
    );
    if settings.workers > 0 {
        let mut cmd = Command::new(&current);
        cmd.args(["__stress-cpu", &settings.workers.to_string()]);
        helpers.push(("CPU", cpu.spawn(cmd, &dir.join("cpu-load.log"))?));
    }
    if let Some(duty) = settings.duty {
        let mut cmd = Command::new(&current);
        cmd.args(["__stress-gpu", &duty.to_string()]);
        helpers.push(("GPU", gpu.spawn(cmd, &dir.join("gpu-load.log"))?));
    }
    for (name, child) in &mut helpers {
        let (file, marker) = if *name == "GPU" {
            ("gpu-load.log", "GPU pressure ready:")
        } else {
            ("cpu-load.log", "CPU contention workers")
        };
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return Err(format!(
                    "{name} load exited before workload start ({status}); see {}",
                    dir.join(file).display()
                ));
            }
            if fs::read_to_string(dir.join(file)).is_ok_and(|s| s.contains(marker)) {
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "{name} load did not become ready; see {}",
                    dir.join(file).display()
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    let mut cmd = Command::new(&current);
    cmd.args(["__stress-target"])
        .args(command)
        .env("SH_RENDER_GPU_CSV", dir.join("gpu.csv"))
        .env("SH_TICK_JSONL", dir.join("ticks.jsonl"))
        .env("SH_STRESS_PID_FILE", dir.join("workload-pid.txt"));
    let log = dir.join("workload.log");
    let mut root = target.spawn(cmd, &log)?;
    let start = Instant::now();
    let mut host = File::create(dir.join("resources.csv")).map_err(|e| e.to_string())?;
    writeln!(
        host,
        "elapsed_ms,target_peak_commit_mib,target_cpu_ms,system_available_ram_mib,system_cpu_busy_pct"
    )
    .map_err(|e| e.to_string())?;
    let mut helper_failure = None;
    let mut least_ram = f64::INFINITY;
    let mut previous_cpu = None;
    let mut cpu_busy = Vec::new();
    let mut next = Duration::ZERO;
    let (status, timed_out) = loop {
        let elapsed = start.elapsed();
        if elapsed >= next {
            let (peak, cpu_ms) = target.job.usage()?;
            let ram = win::available_ram()?;
            least_ram = least_ram.min(ram);
            let now = win::system_cpu()?;
            let busy = previous_cpu
                .replace(now)
                .and_then(|previous| now.busy_since(previous));
            if let Some(pct) = busy {
                cpu_busy.push(pct);
            }
            let busy = busy.map(|pct| format!("{pct:.2}")).unwrap_or_default();
            writeln!(
                host,
                "{},{:.3},{:.3},{ram:.3},{busy}",
                elapsed.as_millis(),
                peak,
                cpu_ms
            )
            .map_err(|e| e.to_string())?;
            next = elapsed + settings.interval;
        }
        for (name, child) in &mut helpers {
            if let Some(exit) = child.try_wait().map_err(|e| e.to_string())? {
                helper_failure = Some(format!(
                    "{name} load stopped early ({exit}); see {name} load log"
                ));
                break;
            }
        }
        if let Some(status) = root.try_wait().map_err(|e| e.to_string())? {
            break (status, false);
        }
        if helper_failure.is_some() || elapsed >= Duration::from_secs(settings.seconds.into()) {
            target.job.stop()?;
            break (
                root.wait().map_err(|e| e.to_string())?,
                helper_failure.is_none(),
            );
        }
        thread::sleep(Duration::from_millis(25));
    };
    let elapsed = start.elapsed();
    // Stop load before analysis, and discard any straggling target descendants.
    cpu.job.stop()?;
    gpu.job.stop()?;
    target.job.stop()?;
    for (_, child) in &mut helpers {
        let _ = child.wait();
    }
    let (peak, cpu_ms) = target.job.usage()?;
    drop(host);
    let telemetry = sampler.finish();
    let memory_text = settings
        .memory_mib
        .map_or("off".into(), |v| format!("{v} MiB"));
    let cpu_text = settings
        .cpu_percent
        .map_or("off".into(), |v| format!("{v}%"));
    let gpu_text = settings.duty.map_or("off".into(), |v| format!("{v}% duty"));
    let evidence = oom_evidence(status.code().unwrap_or(0) as u32, &log);
    let outcome = if helper_failure.is_some() {
        "load failed"
    } else if timed_out {
        "duration elapsed"
    } else if status.success() {
        "exited normally"
    } else {
        "workload failed"
    };
    let mut report = format!(
        "# Resource stress\n\n- Outcome: {outcome} ({status}, {:.2} s)\n- Job commit limit: {memory_text}; peak job commit: {peak:.2} MiB\n- CPU hard cap: {cpu_text}; CPU workers: {}; target job CPU time: {cpu_ms:.2} ms\n- GPU pressure: {gpu_text}; device contention, not a quota\n- Lowest sampled available system RAM: {least_ram:.2} MiB\n- Allocation failure evidence: {evidence}\n",
        elapsed.as_secs_f64(),
        settings.workers
    );
    if !cpu_busy.is_empty() {
        let _ = writeln!(
            report,
            "- System CPU busy (primary processor group), mean/P95: {:.1}% / {:.1}%",
            super::gpu::mean(&cpu_busy),
            super::gpu::p95(&cpu_busy)
        );
    }
    if let Some(error) = &helper_failure {
        let _ = writeln!(report, "- Stress helper: {error}");
    }
    for file in ["gpu-load.log", "cpu-load.log"] {
        if let Ok(s) = fs::read_to_string(dir.join(file))
            && let Some(first) = s.lines().next()
        {
            let _ = writeln!(report, "- {file}: {}", super::clean(first));
        }
    }
    let mut metrics = super::gpu::Metrics::default();
    let gpu_csv = dir.join("gpu.csv");
    if gpu_csv.is_file() {
        match super::gpu_input(&gpu_csv.to_string_lossy()) {
            Ok((m, _)) => metrics = m,
            Err(e) => {
                let _ = writeln!(report, "\nGPU stage input error: {e}");
            }
        }
    }
    if let Some(path) = settings.presentmon {
        let pid = settings.presentmon_pid.or_else(|| {
            fs::read_to_string(dir.join("workload-pid.txt"))
                .ok()?
                .trim()
                .parse()
                .ok()
        });
        let recorded = fs::read(&path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|bytes| {
                let pid = pid.ok_or("target PID missing; pass --presentmon-pid")?;
                super::presentmon::import(&String::from_utf8_lossy(&bytes), Some(pid), &mut metrics)
            });
        if let Err(e) = recorded {
            let _ = writeln!(report, "\nPresentMon input error: {e}");
        }
    }
    if !metrics.is_empty() {
        report.push_str(&super::render(&metrics, None, None, 60.));
    } else {
        report.push_str("\nNo frame or GPU stage capture. Peak commit and process outcomes do not measure stutter.\n");
    }
    match telemetry.and_then(|_| super::telemetry_input(&dir.join("telemetry.csv"))) {
        Ok(md) => report.push_str(&md),
        Err(e) => {
            let _ = writeln!(report, "\nGPU telemetry unavailable: {e}");
        }
    }
    let ticks = dir.join("ticks.jsonl");
    if ticks.is_file() {
        match super::ticks::file(&ticks) {
            Ok(md) => report.push_str(&md),
            Err(e) => {
                let _ = writeln!(report, "\nTick input error: {e}");
            }
        }
    }
    super::write_new(&dir.join("report.md"), report.as_bytes())?;
    println!("Stress capture: {}", dir.display());
    if let Some(e) = helper_failure {
        return Err(e);
    }
    if !timed_out && !status.success() {
        return Err(format!("workload {status}; see report.md and workload.log"));
    }
    Ok(())
}

fn oom_evidence(code: u32, log: &Path) -> &'static str {
    if matches!(code, 0xc0000017 | 0xc000012d | 0x8007000e) {
        return "OS out-of-memory or commit-limit exit status";
    }
    if let Ok(mut file) = File::open(log) {
        let len = file.metadata().map_or(0, |m| m.len());
        let _ = file.seek(SeekFrom::Start(len.saturating_sub(MIB as u64)));
        let mut buf = Vec::new();
        if file.take(MIB as u64).read_to_end(&mut buf).is_ok() {
            let raw = String::from_utf8_lossy(&buf).to_ascii_lowercase();
            if [
                "outofmemoryerror",
                "out of memory",
                "memory allocation of",
                "cannot allocate memory",
                "could not reserve enough space",
                "paging file is too small",
                "native memory allocation",
            ]
            .iter()
            .any(|s| raw.contains(s))
            {
                return "allocation failure text in workload.log; check exact cause there";
            }
        }
    }
    "none detected (the process may handle allocation failures internally)"
}

struct Managed {
    job: win::Job,
}

impl Managed {
    fn new(memory_mib: Option<u32>, percent: Option<u32>) -> Result<Self, String> {
        Ok(Self {
            job: win::Job::new(memory_mib.map(|m| m as usize * MIB), percent)?,
        })
    }
    fn spawn(&mut self, mut cmd: Command, log: &Path) -> Result<Child, String> {
        use std::os::windows::process::CommandExt;
        let stdout = File::create(log).map_err(|e| e.to_string())?;
        let stderr = stdout.try_clone().map_err(|e| e.to_string())?;
        let mut child = cmd
            .creation_flags(0x0800_0000)
            .stdin(Stdio::piped())
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .map_err(|e| e.to_string())?;
        // The wrapper cannot start its workload until this gate has been opened.
        let result = self.job.assign(&child).and_then(|_| {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(&[1])
                .map_err(|e| e.to_string())
        });
        if let Err(e) = result {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        Ok(child)
    }
}

pub fn gated(run: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let mut gate = [0];
    std::io::stdin()
        .read_exact(&mut gate)
        .map_err(|e| e.to_string())?;
    if gate != [1] {
        return Err("stress process did not receive its job gate".into());
    }
    run()
}

pub fn worker_target(cmd: &[String]) -> Result<(), String> {
    let (exe, args) = cmd.split_first().ok_or("workload command is missing")?;
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot launch {exe}: {e}"))?;
    if let Some(file) = std::env::var_os("SH_STRESS_PID_FILE") {
        fs::write(file, child.id().to_string()).map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    process::exit(status.code().unwrap_or(1))
}

pub fn worker_cpu(n: u32) -> Result<(), String> {
    println!("Started {n} CPU contention workers");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    thread::scope(|scope| {
        for i in 0..n {
            scope.spawn(move || {
                let mut state = u64::from(i) + 1;
                loop {
                    for _ in 0..2048 {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                    }
                    black_box(state);
                }
            });
        }
    });
    Ok(())
}

mod win {
    use std::{
        ffi::c_void,
        io,
        mem::{size_of, zeroed},
        os::windows::io::AsRawHandle,
        process::Child,
        ptr,
    };
    type Handle = *mut c_void;
    #[repr(C)]
    struct BasicLimit {
        per_process_time: i64,
        per_job_time: i64,
        flags: u32,
        min_ws: usize,
        max_ws: usize,
        process_limit: u32,
        affinity: usize,
        priority: u32,
        scheduling: u32,
    }
    #[repr(C)]
    struct Extended {
        base: BasicLimit,
        io: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process: usize,
        peak_job: usize,
    }
    #[repr(C)]
    struct Accounting {
        user: i64,
        kernel: i64,
        period_user: i64,
        period_kernel: i64,
        faults: u32,
        total: u32,
        active: u32,
        terminated: u32,
    }
    #[repr(C)]
    struct MemoryStatus {
        size: u32,
        load: u32,
        total_physical: u64,
        avail_physical: u64,
        total_page: u64,
        avail_page: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended: u64,
    }
    const EXTENDED: i32 = 9;
    const CPU_RATE: i32 = 15;
    const ACCOUNTING: i32 = 1;
    const KILL_ON_CLOSE: u32 = 0x2000;
    const JOB_MEMORY: u32 = 0x0200;
    const CPU_ENABLE_AND_HARD_CAP: u32 = 0x0005;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, data: *const c_void, len: u32) -> i32;
        fn QueryInformationJobObject(
            job: Handle,
            class: i32,
            data: *mut c_void,
            len: u32,
            returned: *mut u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, code: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    }
    pub struct Job(Handle);
    impl Job {
        pub fn new(memory: Option<usize>, cpu: Option<u32>) -> Result<Self, String> {
            // A new unnamed job is owned by this handle; it is never inherited by a child.
            let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if handle.is_null() {
                return Err(error("create Job Object"));
            }
            let job = Self(handle);
            // The documented C structures contain integers and pointers with valid zero values.
            let mut ext: Extended = unsafe { zeroed() };
            ext.base.flags = KILL_ON_CLOSE;
            if let Some(bytes) = memory {
                ext.base.flags |= JOB_MEMORY;
                ext.job_memory = bytes;
            }
            job.set(EXTENDED, &ext, "set job memory/lifetime limits")?;
            if let Some(percent) = cpu {
                job.set(
                    CPU_RATE,
                    &[CPU_ENABLE_AND_HARD_CAP, percent * 100],
                    "set CPU hard cap",
                )?;
            }
            Ok(job)
        }
        fn set<T>(&self, class: i32, data: &T, action: &str) -> Result<(), String> {
            check(
                unsafe {
                    SetInformationJobObject(
                        self.0,
                        class,
                        ptr::from_ref(data).cast(),
                        size_of::<T>() as u32,
                    )
                },
                action,
            )
        }
        fn query<T>(&self, class: i32, data: &mut T) -> Result<(), String> {
            check(
                unsafe {
                    QueryInformationJobObject(
                        self.0,
                        class,
                        ptr::from_mut(data).cast(),
                        size_of::<T>() as u32,
                        ptr::null_mut(),
                    )
                },
                "read job accounting",
            )
        }
        pub fn assign(&self, child: &Child) -> Result<(), String> {
            check(
                unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle().cast()) },
                "assign process to job (an outer job may prohibit nesting)",
            )
        }
        pub fn stop(&self) -> Result<(), String> {
            check(
                unsafe { TerminateJobObject(self.0, 0xe0534844) },
                "stop job",
            )
        }
        pub fn usage(&self) -> Result<(f64, f64), String> {
            let (mut mem, mut time): (Extended, Accounting) = unsafe { zeroed() };
            self.query(EXTENDED, &mut mem)?;
            self.query(ACCOUNTING, &mut time)?;
            Ok((
                mem.peak_job as f64 / super::MIB as f64,
                (time.user + time.kernel) as f64 / 10_000.,
            ))
        }
    }
    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }

    impl FileTime {
        fn ticks(self) -> u64 {
            (u64::from(self.hi) << 32) | u64::from(self.lo)
        }
    }

    #[derive(Clone, Copy)]
    pub struct CpuTime {
        idle: u64,
        total: u64,
    }

    impl CpuTime {
        pub fn busy_since(self, previous: Self) -> Option<f64> {
            let total = self.total.checked_sub(previous.total)?;
            let idle = self.idle.checked_sub(previous.idle)?;
            (total > 0 && idle <= total).then(|| 100. * (total - idle) as f64 / total as f64)
        }
    }

    pub fn system_cpu() -> Result<CpuTime, String> {
        let (mut idle, mut kernel, mut user) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        check(
            unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) },
            "read system CPU time",
        )?;
        // GetSystemTimes includes idle time inside kernel time.
        Ok(CpuTime {
            idle: idle.ticks(),
            total: kernel.ticks() + user.ticks(),
        })
    }
    pub fn available_ram() -> Result<f64, String> {
        let mut data: MemoryStatus = unsafe { zeroed() };
        data.size = size_of::<MemoryStatus>() as u32;
        check(
            unsafe { GlobalMemoryStatusEx(&mut data) },
            "read system RAM",
        )?;
        Ok(data.avail_physical as f64 / super::MIB as f64)
    }
    fn error(action: &str) -> String {
        format!("{action}: {}", io::Error::last_os_error())
    }
    fn check(code: i32, action: &str) -> Result<(), String> {
        if code == 0 {
            Err(error(action))
        } else {
            Ok(())
        }
    }
}
