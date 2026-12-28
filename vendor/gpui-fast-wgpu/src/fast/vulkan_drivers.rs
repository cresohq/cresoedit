//! CresoEdit patch: which installed Vulkan drivers can draw on the compositor's graphics card.
//!
//! The Vulkan loader maps every installed driver when an instance is created, also those of cards
//! that never draw a window. This file only decides which ones a window needs; `vulkan_instance`
//! loads them. It uses nothing but `std`, so its tests run without a GPU and without building the
//! crate (`rustc --edition 2024 --test vendor/gpui-fast-wgpu/src/fast/vulkan_drivers.rs`).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

const INTEL: u32 = 0x8086;
const AMD: u32 = 0x1002;
const NVIDIA: u32 = 0x10de;

/// The cards a driver library is made for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cards {
    /// PCI cards of this vendor.
    Vendor(u32),
    /// See [`may_need_hasvk`].
    OldIntel,
    /// None of the vendors above: software, virtual machines, and phone or ARM chips.
    Other,
    /// A driver this file does not know. It might be the one the card needs.
    Unknown,
}

/// Library names up to `.so`, as the drivers' manifests spell them.
const KNOWN_DRIVERS: &[(&str, Cards)] = &[
    ("libvulkan_intel", Cards::Vendor(INTEL)),
    ("libvulkan_intel_hasvk", Cards::OldIntel),
    ("libvulkan_radeon", Cards::Vendor(AMD)),
    ("amdvlk64", Cards::Vendor(AMD)),
    ("libGLX_nvidia", Cards::Vendor(NVIDIA)),
    ("libEGL_nvidia", Cards::Vendor(NVIDIA)),
    ("libvulkan_nouveau", Cards::Vendor(NVIDIA)),
    ("libvulkan_asahi", Cards::Other),
    ("libvulkan_broadcom", Cards::Other),
    ("libvulkan_freedreno", Cards::Other),
    ("libvulkan_gfxstream", Cards::Other),
    ("libvulkan_lvp", Cards::Other),
    ("libvulkan_panfrost", Cards::Other),
    ("libvulkan_powervr_mesa", Cards::Other),
    ("libvulkan_virtio", Cards::Other),
];

fn cards_of(library: &Path) -> Cards {
    let name = library.file_name().unwrap_or_default().to_string_lossy();
    let stem = name.split(".so").next().unwrap_or_default();
    KNOWN_DRIVERS
        .iter()
        .find(|(known, _)| *known == stem)
        .map_or(Cards::Unknown, |(_, cards)| *cards)
}

/// Whether the card may be Intel graphics of generation 7 or 8 (2012 to 2015), the only ones
/// Mesa's `hasvk` drives. Their device IDs start with these bytes.
fn may_need_hasvk(device_id: u32) -> bool {
    matches!(
        device_id >> 8,
        0x01 | 0x04 | 0x0a | 0x0c | 0x0d | 0x0f | 0x16 | 0x22
    )
}

/// The libraries to load for the card with these PCI IDs, in the order of `installed`.
///
/// `None` when the choice is not certain or saves nothing, so that every driver is to be loaded:
/// no driver known to be made for this card is installed, or none can be left out. Drivers this
/// file does not know stay in the list.
pub(crate) fn drivers_for_card(
    installed: &[PathBuf],
    vendor_id: u32,
    device_id: u32,
) -> Option<Vec<PathBuf>> {
    let needed: Vec<PathBuf> = installed
        .iter()
        .filter(|library| match cards_of(library) {
            Cards::Vendor(vendor) => vendor == vendor_id,
            Cards::OldIntel => vendor_id == INTEL && may_need_hasvk(device_id),
            Cards::Other => false,
            Cards::Unknown => true,
        })
        .cloned()
        .collect();
    let has_cards_driver = needed
        .iter()
        .any(|library| cards_of(library) != Cards::Unknown);
    (has_cards_driver && needed.len() < installed.len()).then_some(needed)
}

/// Whether the environment variable `name` tells the Vulkan loader or a layer which drivers or
/// cards to use. The loader ignores the driver variables for an instance that brings its own
/// drivers, and a layer that hides a card would hide the only one, so with any of these set every
/// driver has to be loaded the usual way.
pub(crate) fn chooses_drivers_or_cards(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    matches!(
        &*name,
        "VK_DRIVER_FILES"
            | "VK_ICD_FILENAMES"
            | "VK_ADD_DRIVER_FILES"
            | "DRI_PRIME"
            | "MESA_VK_DEVICE_SELECT"
            | "MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE"
            | "__NV_PRIME_RENDER_OFFLOAD"
            | "__VK_LAYER_NV_optimus"
    ) || name.starts_with("VK_LOADER_DRIVERS_")
        || name.starts_with("VK_LOADER_DEVICE_")
}

/// The folders the Vulkan loader reads driver manifests from, in its order.
pub(crate) fn manifest_folders(var: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let var = |name: &str| var(name).filter(|value| !value.is_empty());
    let home = |folder: &str| var("HOME").map(|home| Path::new(&home).join(folder));
    let list = |name: &str, default: &str| {
        let value = var(name).unwrap_or_else(|| default.into());
        std::env::split_paths(&value).collect::<Vec<_>>()
    };

    let mut roots = Vec::new();
    roots.extend(
        var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home(".config")),
    );
    roots.extend(list("XDG_CONFIG_DIRS", "/etc/xdg"));
    roots.push("/etc".into());
    roots.extend(
        var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home(".local/share")),
    );
    roots.extend(list("XDG_DATA_DIRS", "/usr/local/share:/usr/share"));

    let mut folders: Vec<PathBuf> = Vec::new();
    for root in roots.iter().filter(|root| root.is_absolute()) {
        let folder = root.join("vulkan/icd.d");
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// What `library_path` of a manifest means to the loader: a bare file name is looked up by the
/// dynamic linker, any other relative path starts at the manifest's folder.
pub(crate) fn resolve_library(manifest: &Path, library_path: &str) -> PathBuf {
    match manifest.parent() {
        Some(folder) if library_path.contains('/') => folder.join(library_path),
        _ => library_path.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANV: &str = "libvulkan_intel.so";
    const HASVK: &str = "libvulkan_intel_hasvk.so";
    const RADV: &str = "/usr/lib/x86_64-linux-gnu/libvulkan_radeon.so";
    const NVIDIA_GLX: &str = "libGLX_nvidia.so.0";
    const NOUVEAU: &str = "libvulkan_nouveau.so";
    const LAVAPIPE: &str = "libvulkan_lvp.so";
    const VIRTIO: &str = "libvulkan_virtio.so";
    const UNKNOWN: &str = "/opt/vendor/libnewdriver.so.1";
    const ARROW_LAKE: (u32, u32) = (INTEL, 0x7d67);
    const BROADWELL: (u32, u32) = (INTEL, 0x1616);
    const RADEON: (u32, u32) = (AMD, 0x15bf);
    // Its device ID starts like those of old Intel graphics.
    const GEFORCE: (u32, u32) = (NVIDIA, 0x2204);
    const VIRTIO_GPU: (u32, u32) = (0x1af4, 0x1050);

    #[test]
    fn only_the_drivers_of_the_card_are_needed() {
        let all_of_mesa = [ANV, HASVK, RADV, NOUVEAU, LAVAPIPE, VIRTIO];
        let cases: &[(&str, &[&str], (u32, u32), Option<&[&str]>)] = &[
            ("one card, its driver alone", &[RADV], RADEON, None),
            ("one card, all of Mesa", &all_of_mesa, RADEON, Some(&[RADV])),
            (
                "Intel plus NVIDIA on Intel",
                &[HASVK, ANV, NVIDIA_GLX],
                ARROW_LAKE,
                Some(&[ANV]),
            ),
            (
                "old Intel plus NVIDIA",
                &[HASVK, ANV, NVIDIA_GLX],
                BROADWELL,
                Some(&[HASVK, ANV]),
            ),
            (
                "Intel plus NVIDIA on NVIDIA",
                &[HASVK, ANV, NVIDIA_GLX],
                GEFORCE,
                Some(&[NVIDIA_GLX]),
            ),
            (
                "AMD plus NVIDIA on AMD",
                &[NVIDIA_GLX, RADV],
                RADEON,
                Some(&[RADV]),
            ),
            (
                "AMD plus NVIDIA on NVIDIA",
                &[NVIDIA_GLX, RADV],
                GEFORCE,
                Some(&[NVIDIA_GLX]),
            ),
            (
                "both NVIDIA drivers, in the installed order",
                &[NOUVEAU, ANV, NVIDIA_GLX],
                GEFORCE,
                Some(&[NOUVEAU, NVIDIA_GLX]),
            ),
            (
                "two AMD drivers",
                &[RADV, "/usr/lib/amdvlk64.so"],
                RADEON,
                None,
            ),
            ("software only", &[LAVAPIPE], ARROW_LAKE, None),
            (
                "software and another card's driver",
                &[LAVAPIPE, NVIDIA_GLX],
                ARROW_LAKE,
                None,
            ),
            ("a virtual machine", &all_of_mesa, VIRTIO_GPU, None),
            (
                "an unknown driver stays",
                &[UNKNOWN, ANV, NVIDIA_GLX],
                ARROW_LAKE,
                Some(&[UNKNOWN, ANV]),
            ),
            (
                "only an unknown driver could fit",
                &[UNKNOWN, NVIDIA_GLX],
                ARROW_LAKE,
                None,
            ),
            ("nothing installed", &[], ARROW_LAKE, None),
        ];
        for (name, installed, (vendor, device), expected) in cases {
            let installed: Vec<PathBuf> = installed.iter().map(PathBuf::from).collect();
            let expected = expected.map(|list| list.iter().map(PathBuf::from).collect::<Vec<_>>());
            assert_eq!(
                drivers_for_card(&installed, *vendor, *device),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn a_choice_made_in_the_environment_is_left_to_the_loader() {
        for name in [
            "VK_DRIVER_FILES",
            "VK_ICD_FILENAMES",
            "VK_LOADER_DRIVERS_DISABLE",
            "VK_LOADER_DEVICE_SELECT",
            "DRI_PRIME",
            "__NV_PRIME_RENDER_OFFLOAD",
        ] {
            assert!(chooses_drivers_or_cards(OsStr::new(name)), "{name}");
        }
        for name in ["VK_LOADER_DEBUG", "VK_INSTANCE_LAYERS", "PATH"] {
            assert!(!chooses_drivers_or_cards(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn manifests_are_searched_where_the_loader_searches() {
        let folders = |vars: &[(&str, &str)]| {
            manifest_folders(|name| {
                let (_, value) = vars.iter().find(|(known, _)| *known == name)?;
                Some(value.into())
            })
        };
        let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            folders(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "")]),
            paths(&[
                "/home/u/.config/vulkan/icd.d",
                "/etc/xdg/vulkan/icd.d",
                "/etc/vulkan/icd.d",
                "/home/u/.local/share/vulkan/icd.d",
                "/usr/local/share/vulkan/icd.d",
                "/usr/share/vulkan/icd.d",
            ])
        );
        assert_eq!(
            folders(&[
                ("HOME", "/home/u"),
                ("XDG_CONFIG_HOME", "/c"),
                ("XDG_CONFIG_DIRS", "/etc"),
                ("XDG_DATA_HOME", "/d"),
                ("XDG_DATA_DIRS", "/run/opengl-driver/share:relative:/d"),
            ]),
            paths(&[
                "/c/vulkan/icd.d",
                "/etc/vulkan/icd.d",
                "/d/vulkan/icd.d",
                "/run/opengl-driver/share/vulkan/icd.d",
            ])
        );
    }

    #[test]
    fn library_paths_are_resolved_as_the_loader_does() {
        let manifest = Path::new("/usr/share/vulkan/icd.d/x.json");
        for (path, expected) in [
            ("libvulkan_intel.so", "libvulkan_intel.so"),
            ("/usr/lib/libvulkan_intel.so", "/usr/lib/libvulkan_intel.so"),
            ("./libx.so", "/usr/share/vulkan/icd.d/libx.so"),
        ] {
            assert_eq!(
                resolve_library(manifest, path),
                PathBuf::from(expected),
                "{path}"
            );
        }
    }
}
