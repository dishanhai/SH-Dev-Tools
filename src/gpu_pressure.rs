//! Bounded, headless D3D11 compute workload. NVIDIA/PresentMon telemetry is
//! independent: a pacing setting is not a cap or a measured GPU percentage.

use std::{
    ffi::{CStr, c_char, c_void},
    ptr::{NonNull, null, null_mut},
    thread,
    time::{Duration, Instant},
};

type Raw = *mut c_void;
type HResult = i32;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const FACTORY6: Guid = Guid(
    0xc1b6694f,
    0xff09,
    0x44a9,
    [0xb0, 0x3c, 0x77, 0x90, 0x0a, 0x0a, 0x1d, 0x17],
);
const ADAPTER1: Guid = Guid(
    0x29038f61,
    0x3839,
    0x4626,
    [0x91, 0xfd, 0x08, 0x68, 0x79, 0x01, 0x1a, 0x05],
);
const DXGI_ERROR_NOT_FOUND: HResult = 0x887a0002_u32 as i32;
const SOFTWARE_ADAPTER: u32 = 2;
const HIGH_PERFORMANCE: u32 = 2;
const DRIVER_TYPE_UNKNOWN: u32 = 0; // Explicit adapter supplied.
const FEATURE_LEVEL_11_0: u32 = 0xb000;
const D3D11_SDK_VERSION: u32 = 7;
const BIND_UNORDERED_ACCESS: u32 = 0x80;
const RESOURCE_MISC_BUFFER_STRUCTURED: u32 = 0x40;
const UAV_DIMENSION_BUFFER: u32 = 1;
const QUERY_EVENT: u32 = 0;
const ASYNC_GETDATA_DONOTFLUSH: u32 = 1;
const THREADS_PER_GROUP: u32 = 64;
const GROUPS: u32 = 256;
const DISPATCHES_PER_BATCH: u32 = 4;

#[repr(C)]
#[derive(Default)]
struct BufferDesc {
    byte_width: u32,
    usage: u32,
    bind_flags: u32,
    cpu_access_flags: u32,
    misc_flags: u32,
    structure_byte_stride: u32,
}

#[repr(C)]
struct UavBufferDesc {
    format: u32,
    dimension: u32,
    first_element: u32,
    num_elements: u32,
    flags: u32,
}

#[repr(C)]
struct QueryDesc {
    query: u32,
    misc_flags: u32,
}

#[repr(C)]
struct AdapterDesc1 {
    description: [u16; 128],
    vendor_id: u32,
    device_id: u32,
    subsystem_id: u32,
    revision: u32,
    dedicated_video_memory: usize,
    dedicated_system_memory: usize,
    shared_system_memory: usize,
    luid_low: u32,
    luid_high: i32,
    flags: u32,
}

#[link(name = "dxgi")]
unsafe extern "system" {
    fn CreateDXGIFactory1(iid: *const Guid, factory: *mut Raw) -> HResult;
}

#[link(name = "d3d11")]
unsafe extern "system" {
    fn D3D11CreateDevice(
        adapter: Raw,
        driver_type: u32,
        software: Raw,
        flags: u32,
        feature_levels: *const u32,
        feature_level_count: u32,
        sdk_version: u32,
        device: *mut Raw,
        feature_level: *mut u32,
        immediate_context: *mut Raw,
    ) -> HResult;
}

#[link(name = "d3dcompiler")]
unsafe extern "system" {
    fn D3DCompile(
        source: *const c_void,
        source_size: usize,
        source_name: *const c_char,
        defines: Raw,
        include: Raw,
        entry: *const c_char,
        target: *const c_char,
        flags1: u32,
        flags2: u32,
        code: *mut Raw,
        errors: *mut Raw,
    ) -> HResult;
}

// Slots are from the C vtables in the Windows SDK headers d3d11.h,
// d3dcommon.h, dxgi.h and dxgi1_6.h. Each call declares the actual signature;
// an object never crosses threads and every acquired reference is released.
macro_rules! method {
    ($object:expr, $slot:expr, $signature:ty) => {{
        let object: &Com = $object;
        // SAFETY: every call site identifies the Windows SDK interface and slot.
        unsafe { std::mem::transmute::<Raw, $signature>(object.slot($slot)) }
    }};
}

struct Com(NonNull<c_void>);

impl Com {
    fn new(raw: Raw) -> Option<Self> {
        NonNull::new(raw).map(Self)
    }

    fn require(raw: Raw, label: &str) -> Result<Self, String> {
        Self::new(raw).ok_or_else(|| format!("{label} returned a null COM interface"))
    }

    fn raw(&self) -> Raw {
        self.0.as_ptr()
    }

    unsafe fn slot(&self, index: usize) -> Raw {
        // SAFETY: the first word of a COM interface is its vtable.
        unsafe { *(*self.raw().cast::<*const Raw>()).add(index) }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        let release = method!(self, 2, unsafe extern "system" fn(Raw) -> u32);
        // SAFETY: every Com owns one IUnknown reference.
        unsafe { release(self.raw()) };
    }
}

fn checked(status: HResult, operation: &str) -> Result<(), String> {
    if status < 0 {
        Err(format!(
            "{operation} failed (HRESULT 0x{:08x})",
            status as u32
        ))
    } else {
        Ok(())
    }
}

fn hardware_adapter() -> Result<(Com, String, u64), String> {
    let mut factory = null_mut();
    checked(
        unsafe { CreateDXGIFactory1(&FACTORY6, &mut factory) },
        "CreateDXGIFactory1(IDXGIFactory6)",
    )?;
    let factory = Com::require(factory, "CreateDXGIFactory1")?;
    let next = method!(
        &factory,
        29, // IDXGIFactory6::EnumAdapterByGpuPreference
        unsafe extern "system" fn(Raw, u32, u32, *const Guid, *mut Raw) -> HResult
    );
    for index in 0.. {
        let mut raw = null_mut();
        let hr = unsafe { next(factory.raw(), index, HIGH_PERFORMANCE, &ADAPTER1, &mut raw) };
        if hr == DXGI_ERROR_NOT_FOUND {
            break;
        }
        checked(hr, "IDXGIFactory6::EnumAdapterByGpuPreference")?;
        let adapter = Com::require(raw, "EnumAdapterByGpuPreference")?;
        let get_desc = method!(
            &adapter,
            10, // IDXGIAdapter1::GetDesc1
            unsafe extern "system" fn(Raw, *mut AdapterDesc1) -> HResult
        );
        let mut desc = std::mem::MaybeUninit::<AdapterDesc1>::uninit();
        checked(
            unsafe { get_desc(adapter.raw(), desc.as_mut_ptr()) },
            "IDXGIAdapter1::GetDesc1",
        )?;
        // SAFETY: GetDesc1 fills this structure on success.
        let desc = unsafe { desc.assume_init() };
        if desc.flags & SOFTWARE_ADAPTER == 0 {
            let end = desc
                .description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.description.len());
            let name = String::from_utf16_lossy(&desc.description[..end]);
            let luid = (u64::from(desc.luid_high as u32) << 32) | u64::from(desc.luid_low);
            return Ok((adapter, name, luid));
        }
    }
    Err("no hardware DXGI adapter available for GPU pressure".into())
}

const COMPUTE: &[u8] = br#"
RWStructuredBuffer<uint> output : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint x = output[id.x] ^ (id.x + 1u);
    [loop] for (uint i = 0; i < 512u; ++i) {
        x ^= x << 13u;
        x ^= x >> 17u;
        x ^= x << 5u;
        x += i * 2654435761u;
    }
    output[id.x] = x;
}
"#;

fn bytecode() -> Result<Com, String> {
    let mut code = null_mut();
    let mut errors = null_mut();
    let hr = unsafe {
        D3DCompile(
            COMPUTE.as_ptr().cast(),
            COMPUTE.len(),
            c"shdt-gpu-pressure".as_ptr(),
            null_mut(),
            null_mut(),
            c"main".as_ptr(),
            c"cs_5_0".as_ptr(),
            0,
            0,
            &mut code,
            &mut errors,
        )
    };
    let errors = Com::new(errors);
    let code = Com::new(code);
    if let Err(status) = checked(hr, "D3DCompile") {
        let extra = errors
            .as_ref()
            .map(|blob| {
                let ptr = method!(blob, 3, unsafe extern "system" fn(Raw) -> Raw);
                let size = method!(blob, 4, unsafe extern "system" fn(Raw) -> usize);
                let bytes = unsafe {
                    std::slice::from_raw_parts(ptr(blob.raw()).cast::<u8>(), size(blob.raw()))
                };
                CStr::from_bytes_until_nul(bytes)
                    .map(|text| text.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned())
            })
            .unwrap_or_default();
        return Err(format!("{status}: {extra}"));
    }
    code.ok_or_else(|| "D3DCompile returned no bytecode".into())
}

pub fn run(duty: u32) -> Result<(), String> {
    if !(1..=100).contains(&duty) {
        return Err("GPU pressure pacing must be 1–100".into());
    }
    let (adapter, name, luid) = hardware_adapter()?;
    let mut device = null_mut();
    let mut context = null_mut();
    let hr = unsafe {
        D3D11CreateDevice(
            adapter.raw(),
            DRIVER_TYPE_UNKNOWN,
            null_mut(),
            0,
            &FEATURE_LEVEL_11_0,
            1,
            D3D11_SDK_VERSION,
            &mut device,
            null_mut(),
            &mut context,
        )
    };
    checked(hr, "D3D11CreateDevice (hardware feature level 11.0)")?;
    let device = Com::require(device, "D3D11CreateDevice")?;
    let context = Com::require(context, "D3D11 immediate context")?;
    let code = bytecode()?;
    let ptr = method!(&code, 3, unsafe extern "system" fn(Raw) -> Raw); // ID3DBlob
    let size = method!(&code, 4, unsafe extern "system" fn(Raw) -> usize);
    let create_shader = method!(
        &device,
        18, // ID3D11Device::CreateComputeShader
        unsafe extern "system" fn(Raw, Raw, usize, Raw, *mut Raw) -> HResult
    );
    let mut shader = null_mut();
    checked(
        unsafe {
            create_shader(
                device.raw(),
                ptr(code.raw()),
                size(code.raw()),
                null_mut(),
                &mut shader,
            )
        },
        "ID3D11Device::CreateComputeShader",
    )?;
    let shader = Com::require(shader, "CreateComputeShader")?;

    #[repr(C)]
    struct InitialData {
        data: *const c_void,
        row_pitch: u32,
        slice_pitch: u32,
    }
    let count = THREADS_PER_GROUP * GROUPS;
    let initial = vec![0_u32; count as usize];
    let init = InitialData {
        data: initial.as_ptr().cast(),
        row_pitch: 0,
        slice_pitch: 0,
    };
    let desc = BufferDesc {
        byte_width: count * 4,
        bind_flags: BIND_UNORDERED_ACCESS,
        misc_flags: RESOURCE_MISC_BUFFER_STRUCTURED,
        structure_byte_stride: 4,
        ..BufferDesc::default()
    };
    let mut buffer = null_mut();
    let create_buffer = method!(
        &device,
        3, // ID3D11Device::CreateBuffer
        unsafe extern "system" fn(Raw, *const BufferDesc, *const InitialData, *mut Raw) -> HResult
    );
    checked(
        unsafe { create_buffer(device.raw(), &desc, &init, &mut buffer) },
        "ID3D11Device::CreateBuffer",
    )?;
    let buffer = Com::require(buffer, "CreateBuffer")?;

    let mut view = null_mut();
    let create_view = method!(
        &device,
        8, // ID3D11Device::CreateUnorderedAccessView
        unsafe extern "system" fn(Raw, Raw, *const UavBufferDesc, *mut Raw) -> HResult
    );
    let view_desc = UavBufferDesc {
        format: 0, // DXGI_FORMAT_UNKNOWN for a structured buffer.
        dimension: UAV_DIMENSION_BUFFER,
        first_element: 0,
        num_elements: count,
        flags: 0,
    };
    checked(
        unsafe { create_view(device.raw(), buffer.raw(), &view_desc, &mut view) },
        "ID3D11Device::CreateUnorderedAccessView",
    )?;
    let view = Com::require(view, "CreateUnorderedAccessView")?;

    let create_query = method!(
        &device,
        24, // ID3D11Device::CreateQuery
        unsafe extern "system" fn(Raw, *const QueryDesc, *mut Raw) -> HResult
    );
    let mut event = null_mut();
    checked(
        unsafe {
            create_query(
                device.raw(),
                &QueryDesc {
                    query: QUERY_EVENT,
                    misc_flags: 0,
                },
                &mut event,
            )
        },
        "ID3D11Device::CreateQuery",
    )?;
    let event = Com::require(event, "CreateQuery")?;

    let set_views = method!(
        &context,
        68,
        unsafe extern "system" fn(Raw, u32, u32, *const Raw, *const u32)
    );
    let set_shader = method!(
        &context,
        69,
        unsafe extern "system" fn(Raw, Raw, *const Raw, u32)
    );
    let dispatch = method!(&context, 41, unsafe extern "system" fn(Raw, u32, u32, u32));
    let end = method!(&context, 28, unsafe extern "system" fn(Raw, Raw));
    let get_data = method!(
        &context,
        29,
        unsafe extern "system" fn(Raw, Raw, Raw, u32, u32) -> HResult
    );
    let flush = method!(&context, 111, unsafe extern "system" fn(Raw));
    unsafe {
        set_views(context.raw(), 0, 1, &view.raw(), null());
        set_shader(context.raw(), shader.raw(), null(), 0);
    }

    let mut ready = false;
    loop {
        let begin = Instant::now();
        unsafe {
            for _ in 0..DISPATCHES_PER_BATCH {
                dispatch(context.raw(), GROUPS, 1, 1);
            }
            end(context.raw(), event.raw());
            flush(context.raw());
        }
        // Reusing one query only after it completes bounds pending GPU work.
        // Sleep while waiting to avoid generating CPU pressure unintentionally.
        loop {
            let hr = unsafe {
                get_data(
                    context.raw(),
                    event.raw(),
                    null_mut(),
                    0,
                    ASYNC_GETDATA_DONOTFLUSH,
                )
            };
            checked(hr, "ID3D11DeviceContext::GetData")?;
            if hr == 0 {
                break;
            }
            if begin.elapsed() >= Duration::from_secs(10) {
                return Err("D3D11 GPU pressure batch did not complete within 10 seconds".into());
            }
            thread::sleep(Duration::from_millis(1));
        }
        if !ready {
            eprintln!(
                "GPU pressure ready: {name}, adapter LUID {luid:016x}, pacing {duty}% (not a GPU cap)"
            );
            ready = true;
        }
        if duty < 100 {
            thread::sleep(
                begin
                    .elapsed()
                    .mul_f64(f64::from(100 - duty) / f64::from(duty)),
            );
        }
    }
}
