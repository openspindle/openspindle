//! The window's GPU: which adapter eframe's wgpu renderer takes, the framebuffer it draws into
//! (shared with the viewer, whose pipelines must match it) and where GPU errors go.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use eframe::egui;
use eframe::egui_wgpu::{self, RenderState, WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu;
use openspindle_viewer::GpuTarget;

/// The framebuffer egui-wgpu's render pass has: NativeOptions sets it up, and the viewer's
/// pipelines are built for it. egui-wgpu may draw with fewer samples than asked for (none on
/// OpenGL); `RenderState::msaa_samples` says how many it does.
pub struct Framebuffer {
    /// Depth bits, as NativeOptions takes them (24: `Depth24Plus`).
    pub depth_bits: u8,
    /// Samples per pixel (MSAA).
    pub samples: u16,
}

pub const FRAMEBUFFER: Framebuffer = Framebuffer { depth_bits: 24, samples: 4 };

impl Framebuffer {
    /// What the viewer draws into: the window's colour format and samples; None for depth bits
    /// wgpu has no format for.
    pub fn target(&self, render_state: &RenderState) -> Option<GpuTarget> {
        let depth_format = egui_wgpu::depth_format_from_bits(self.depth_bits, 0)?;
        Some(GpuTarget {
            color_format: render_state.target_format,
            depth_format,
            samples: render_state.msaa_samples,
        })
    }
}

/// The backends tried, in order: the platform's own API first. WGPU_BACKEND overrides them.
fn preferred_backends() -> &'static [wgpu::Backend] {
    if cfg!(target_os = "macos") {
        &[wgpu::Backend::Metal]
    } else if cfg!(windows) {
        &[wgpu::Backend::Dx12, wgpu::Backend::Vulkan]
    } else {
        &[wgpu::Backend::Vulkan, wgpu::Backend::Gl]
    }
}

/// The backends eframe starts: `WGPU_BACKEND` if set, else the first of the preferred ones that
/// has a hardware adapter, on its own; with none, all of them (their software adapters).
///
/// Starting a backend loads its drivers. Started together, DX12 and Vulkan would load every
/// installed Vulkan driver even where DX12 is picked, and a broken one can crash the app before
/// it shows anything (SolidCraft saw Intel's `igvk64.dll` do so).
fn backends(order: &[wgpu::Backend]) -> wgpu::Backends {
    if let Some(backends) = wgpu::Backends::from_env() {
        return backends;
    }
    let all = order.iter().fold(wgpu::Backends::empty(), |all, backend| all | wgpu::Backends::from(*backend));
    if order.len() < 2 {
        return all;
    }
    let chosen = order.iter().map(|b| wgpu::Backends::from(*b)).find(|b| has_hardware_adapter(*b));
    log::info!("Graphics backends: {:?}", chosen.unwrap_or(all));
    chosen.unwrap_or(all)
}

/// Whether `backends`, started on their own, have an adapter that is not a software renderer.
fn has_hardware_adapter(backends: wgpu::Backends) -> bool {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let adapters = pollster::block_on(instance.enumerate_adapters(backends));
    adapters.iter().any(|adapter| adapter.get_info().device_type != wgpu::DeviceType::Cpu)
}

/// Integrated GPUs first: the app draws little, and a laptop's battery lasts.
fn power_rank(device_type: wgpu::DeviceType) -> u8 {
    match device_type {
        wgpu::DeviceType::IntegratedGpu => 0,
        wgpu::DeviceType::DiscreteGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 3,
        wgpu::DeviceType::Cpu => 4,
    }
}

/// eframe's wgpu setup: the backends [`backends`] starts, and among the adapters that can
/// present to the window, a hardware one before a software renderer (whatever its backend: a
/// GPU on OpenGL draws faster than lavapipe on Vulkan), then the first backend in order and the
/// lowest-power device.
pub fn wgpu_options() -> egui_wgpu::WgpuConfiguration {
    let order = preferred_backends();
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = backends(order);
    setup.power_preference = wgpu::PowerPreference::LowPower;
    setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
        adapters
            .iter()
            .filter(|adapter| surface.is_none_or(|surface| adapter.is_surface_supported(surface)))
            .min_by_key(|adapter| {
                let info = adapter.get_info();
                let backend = order.iter().position(|b| *b == info.backend).unwrap_or(order.len());
                let software = info.device_type == wgpu::DeviceType::Cpu;
                (software, backend, power_rank(info.device_type))
            })
            .cloned()
            .ok_or_else(|| {
                let found: Vec<String> = adapters
                    .iter()
                    .map(|adapter| egui_wgpu::adapter_info_summary(&adapter.get_info()))
                    .collect();
                if found.is_empty() {
                    "no graphics adapter was found".to_owned()
                } else {
                    format!("no graphics adapter can draw into the window (found: {})", found.join("; "))
                }
            })
    }));
    egui_wgpu::WgpuConfiguration { wgpu_setup: WgpuSetup::CreateNew(setup), ..Default::default() }
}

/// GPU errors nothing caught (wgpu panics on them by default) go to the log instead, the first
/// few of them: a broken pipeline would otherwise log every frame.
pub fn log_uncaught_errors(render_state: &RenderState) {
    const LOGGED: u32 = 10;
    let count = AtomicU32::new(0);
    render_state.device.on_uncaptured_error(Arc::new(move |error| {
        let seen = count.fetch_add(1, Ordering::Relaxed);
        if seen < LOGGED {
            log::error!("GPU error: {error}");
        } else if seen == LOGGED {
            log::error!("GPU error: {error} (further GPU errors are not logged)");
        }
    }));
}

/// Why the GPU device was lost (a GPU reset, an unplugged eGPU), once it is: the 3D views say so
/// and stop drawing. The loss is logged, and the window repaints so the views show it at once.
pub fn watch_device_lost(render_state: &RenderState, ctx: egui::Context) -> Arc<OnceLock<String>> {
    let lost = Arc::new(OnceLock::new());
    let reason = lost.clone();
    render_state.device.set_device_lost_callback(move |kind, message| {
        log::error!("GPU device lost ({kind:?}): {message}");
        let text = if message.trim().is_empty() { "the GPU device was lost".to_owned() } else { message };
        let _ = reason.set(text);
        ctx.request_repaint();
    });
    lost
}

/// The adapter, backend and surface format, for the log.
pub fn describe(render_state: &RenderState) -> String {
    let info = render_state.adapter.get_info();
    format!(
        "{} ({:?}, {:?}), drawing {:?} with depth {} and {}x MSAA",
        info.name,
        info.backend,
        info.device_type,
        render_state.target_format,
        egui_wgpu::depth_format_from_bits(FRAMEBUFFER.depth_bits, 0)
            .map_or_else(|| "none".to_owned(), |format| format!("{format:?}")),
        render_state.msaa_samples
    )
}
