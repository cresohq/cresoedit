//! A Vulkan instance that loads only the compositor card's drivers (Linux).
//!
//! The usual ways to limit the Vulkan loader are environment variables. Every child process would
//! inherit them (a program started from here may need the other card), and setting one while
//! threads run is undefined behavior. So the drivers are opened here and handed to the loader for this one
//! instance, through `VK_LUNARG_direct_driver_loading` in its exclusive mode. Other instances in
//! the process still get every driver.
//!
//! wgpu can create such an instance with a callback, but asks the loader for its extensions first,
//! and the loader answers by loading every driver. Hence the instance is created here, with the
//! extensions the chosen drivers report, and passed on to wgpu.
//!
//! The instance is kept only when the usual selection settles on the compositor's card there.
//! Otherwise everything goes on with all drivers, as it does when the card is unknown, the loader
//! or the driver is too old, a variable chooses drivers or cards, or the validation layer is on. A
//! lost device goes through the same steps.
//!
//! wgpu has no display handle for such an instance, so every surface is created with the handle of
//! its window. `ash` must have the version `wgpu-hal` uses. To see the choice, log
//! `creso_kit_wgpu` at `info`; `/proc/<pid>/maps` then lists no library of another card.

use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use ash::{ext, khr, lunarg, vk};
use libloading::os::unix::{Library, RTLD_LAZY, RTLD_LOCAL};
use wgpu::hal;

use super::vulkan_drivers::{
    chooses_drivers_or_cards, drivers_for_card, manifest_folders, resolve_library,
};
use crate::CompositorGpuHint;

/// The first loader release with `VK_LUNARG_direct_driver_loading`. An older one would load every
/// driver only to find that it does not know the extension.
const FIRST_LOADER: u32 = vk::make_api_version(0, 1, 3, 241);

/// The driver interface the extension asks for: everything is reached through
/// `vk_icdGetInstanceProcAddr`.
const DRIVER_INTERFACE: u32 = 7;

/// What wgpu-hal enables when it creates the instance itself, without its debugging extensions.
const WANTED_EXTENSIONS: [&CStr; 6] = [
    khr::surface::NAME,
    khr::xlib_surface::NAME,
    khr::xcb_surface::NAME,
    khr::wayland_surface::NAME,
    ext::swapchain_colorspace::NAME,
    khr::get_physical_device_properties2::NAME,
];

type GetInstanceProcAddr =
    unsafe extern "system" fn(vk::Instance, *const c_char) -> vk::PFN_vkVoidFunction;
type NegotiateInterfaceVersion = unsafe extern "system" fn(*mut u32) -> vk::Result;

/// An instance with only the drivers made for `gpu`, or `None` when every driver has to be loaded.
/// The caller still has to check that the instance offers that card.
pub(crate) fn instance_for_gpu(gpu: &CompositorGpuHint) -> Option<wgpu::Instance> {
    if std::env::vars_os().any(|(name, _)| chooses_drivers_or_cards(&name)) {
        return None;
    }
    let libraries = drivers_for_card(&installed_drivers(), gpu.vendor_id, gpu.device_id)?;
    match create_instance(&libraries) {
        Ok(instance) => {
            log::info!("Loaded only the compositor card's Vulkan drivers: {libraries:?}");
            Some(instance)
        }
        Err(error) => {
            log::info!("Cannot load only {libraries:?} ({error:#}), loading every driver");
            None
        }
    }
}

/// The libraries of all installed drivers, in the order in which the loader finds them.
fn installed_drivers() -> Vec<PathBuf> {
    let mut libraries = Vec::new();
    for folder in manifest_folders(|name| std::env::var_os(name)) {
        // Most of these folders do not exist.
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for manifest in entries.flatten().map(|entry| entry.path()) {
            if manifest
                .extension()
                .is_none_or(|extension| extension != "json")
            {
                continue;
            }
            match read_manifest(&manifest) {
                Ok(library) if !libraries.contains(&library) => libraries.push(library),
                Ok(_) => {}
                Err(error) => log::info!("Skipping Vulkan driver {manifest:?}: {error:#}"),
            }
        }
    }
    libraries
}

fn read_manifest(manifest: &Path) -> Result<PathBuf> {
    let content: serde_json::Value = serde_json::from_slice(&std::fs::read(manifest)?)?;
    let library = content["ICD"]["library_path"]
        .as_str()
        .context("no library_path")?;
    Ok(resolve_library(manifest, library))
}

/// A driver library that stays mapped until this is dropped.
struct Driver {
    get_instance_proc_addr: GetInstanceProcAddr,
    _library: Library,
}

impl Driver {
    fn new(library: Library) -> Result<Self> {
        // SAFETY: The loader's driver interface defines the name and the signature.
        let get_instance_proc_addr =
            unsafe { *library.get::<GetInstanceProcAddr>(b"vk_icdGetInstanceProcAddr\0")? };
        let driver = Self {
            get_instance_proc_addr,
            _library: library,
        };
        let negotiate = driver.function(c"vk_icdNegotiateLoaderICDInterfaceVersion")?;
        // SAFETY: The driver interface defines this signature for the name.
        let negotiate: NegotiateInterfaceVersion = unsafe { std::mem::transmute(negotiate) };
        let mut version = DRIVER_INTERFACE;
        // SAFETY: `version` is valid for reads and writes during the call.
        unsafe { negotiate(&mut version) }.result()?;
        ensure!(
            version >= DRIVER_INTERFACE,
            "driver interface {version} is too old"
        );
        Ok(driver)
    }

    fn function(&self, name: &CStr) -> Result<unsafe extern "system" fn()> {
        // SAFETY: These functions may be asked for without an instance; `name` ends in a null.
        unsafe { (self.get_instance_proc_addr)(vk::Instance::null(), name.as_ptr()) }
            .with_context(|| format!("the driver has no {name:?}"))
    }

    fn extensions(&self) -> Result<Vec<vk::ExtensionProperties>> {
        let enumerate = self.function(c"vkEnumerateInstanceExtensionProperties")?;
        // SAFETY: Vulkan defines this signature for the name.
        let enumerate: vk::PFN_vkEnumerateInstanceExtensionProperties =
            unsafe { std::mem::transmute(enumerate) };
        let mut count = 0;
        // SAFETY: Without an array the driver only writes the count.
        unsafe { enumerate(std::ptr::null(), &mut count, std::ptr::null_mut()) }.result()?;
        let mut extensions = vec![vk::ExtensionProperties::default(); count as usize];
        // SAFETY: The array has `count` elements.
        unsafe { enumerate(std::ptr::null(), &mut count, extensions.as_mut_ptr()) }.result()?;
        extensions.truncate(count as usize);
        Ok(extensions)
    }
}

fn create_instance(libraries: &[PathBuf]) -> Result<wgpu::Instance> {
    // SAFETY: Loading the system's Vulkan loader, as wgpu-hal does.
    let entry = unsafe { ash::Entry::load() }?;
    // SAFETY: No preconditions beyond a loaded entry.
    let loader = unsafe { entry.try_enumerate_instance_version() }?.unwrap_or_default();
    ensure!(loader >= FIRST_LOADER, "the Vulkan loader is too old");

    // Debug builds use the validation layer when it is installed, which only wgpu sets up.
    let mut flags = crate::fast::limits::instance_flags();
    if flags.contains(wgpu::InstanceFlags::VALIDATION) {
        // SAFETY: No preconditions beyond a loaded entry.
        let layers = unsafe { entry.enumerate_instance_layer_properties() }?;
        if layers
            .iter()
            .any(|layer| layer.layer_name_as_c_str() == Ok(c"VK_LAYER_KHRONOS_validation"))
        {
            bail!("the validation layer is installed");
        }
    }
    flags.remove(wgpu::InstanceFlags::debugging());

    let mut drivers = Vec::new();
    for path in libraries {
        // SAFETY: The loader opens the same libraries with the same flags.
        match unsafe { Library::open(Some(path), RTLD_LAZY | RTLD_LOCAL) } {
            Ok(library) => drivers.push(Driver::new(library).with_context(|| format!("{path:?}"))?),
            // For example a 32-bit driver. The loader skips it as well.
            Err(error) => log::info!("Skipping Vulkan driver {path:?}: {error}"),
        }
    }
    ensure!(!drivers.is_empty(), "no driver could be opened");

    let mut offered = Vec::new();
    for driver in &drivers {
        offered.extend(driver.extensions()?);
    }
    let mut extensions = WANTED_EXTENSIONS.to_vec();
    extensions.retain(|wanted| {
        offered
            .iter()
            .any(|extension| extension.extension_name_as_c_str() == Ok(*wanted))
    });

    let infos: Vec<_> = drivers
        .iter()
        .map(|driver| {
            vk::DirectDriverLoadingInfoLUNARG::default()
                .pfn_get_instance_proc_addr(Some(driver.get_instance_proc_addr))
        })
        .collect();
    let mut list = vk::DirectDriverLoadingListLUNARG::default()
        .mode(vk::DirectDriverLoadingModeLUNARG::EXCLUSIVE)
        .drivers(&infos);
    let names: Vec<_> = extensions
        .iter()
        .chain([&lunarg::direct_driver_loading::NAME])
        .map(|name| name.as_ptr())
        .collect();
    // The name and versions wgpu-hal reports, so drivers treat both instances alike.
    let application = vk::ApplicationInfo::default()
        .application_name(c"wgpu")
        .application_version(1)
        .engine_name(c"wgpu-hal")
        .engine_version(2)
        .api_version(vk::API_VERSION_1_3);
    let info = vk::InstanceCreateInfo::default()
        .application_info(&application)
        .enabled_extension_names(&names)
        .push_next(&mut list);
    // SAFETY: `info` and everything it points to live until the call returns, and `drivers`, whose
    // code the instance runs, until it is destroyed.
    let raw = unsafe { entry.create_instance(&info, None) }?;

    let destroy = {
        let (entry, raw) = (entry.clone(), raw.clone());
        Box::new(move || {
            // SAFETY: wgpu-hal calls this once, after everything made from the instance is gone.
            unsafe { raw.destroy_instance(None) };
            // The instance ran their code, so they are unloaded last.
            drop(drivers);
            drop(entry);
        })
    };
    // SAFETY: `raw` was created above from `entry` with these extensions, and stays valid until
    // `destroy` is called.
    let instance = unsafe {
        hal::vulkan::Instance::from_raw(
            entry,
            raw,
            loader,
            0,
            None,
            extensions,
            flags,
            wgpu::MemoryBudgetThresholds::default(),
            // Only used for Mesa before 21.2, whose drivers have an older driver interface.
            false,
            Default::default(),
            None,
            Some(destroy),
        )
    }?;
    // SAFETY: A valid instance that only wgpu uses from here on.
    Ok(unsafe { wgpu::Instance::from_hal::<hal::api::Vulkan>(instance) })
}
