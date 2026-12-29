// Modified for creso-kit; see kit/ORIGIN.md.
//! Runtime identity of the host operating system.
//!
//! Backends provide this identity; consumers read it through the application.

/// The host operating system the application runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlatformInfo {
    /// The operating system whose input conventions the application follows.
    pub os: OperatingSystem,
}

/// The host operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OperatingSystem {
    /// Apple's desktop operating system.
    Mac,
    /// Microsoft Windows.
    Windows,
    /// Linux.
    Linux,
    /// FreeBSD.
    FreeBsd,
    /// The backend could not identify the host operating system.
    Unknown,
}

impl PlatformInfo {
    /// Whether the host operating system is macOS.
    pub fn is_mac(self) -> bool {
        self.os == OperatingSystem::Mac
    }
}

/// Thermal state of the system
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermalState {
    /// System has no thermal constraints
    Nominal,
    /// System is slightly constrained, reduce discretionary work
    Fair,
    /// System is moderately constrained, reduce CPU/GPU intensive work
    Serious,
    /// System is critically constrained, minimize all resource usage
    Critical,
}
