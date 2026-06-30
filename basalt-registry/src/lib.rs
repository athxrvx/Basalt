//! # basalt-registry
//!
//! Distro metadata registry for Basalt.
//!
//! Provides the [`DistroType`] enum which maps supported Linux distributions
//! to their container image URLs and native package manager commands. This is
//! the single source of truth for anything distro-specific — adding support
//! for a new distro means extending this enum and its `impl` block.
//!
//! Currently supported distros:
//! - `archlinux` / `arch` — pacman
//! - `fedora` — dnf
//! - `ubuntu` — apt
//! - `debian` — apt

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DistroType {
    ArchLinux,
    Fedora,
    Ubuntu,
    Debian,
}

impl DistroType {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "archlinux" | "arch" => Some(Self::ArchLinux),
            "fedora" => Some(Self::Fedora),
            "ubuntu" => Some(Self::Ubuntu),
            "debian" => Some(Self::Debian),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::ArchLinux => "archlinux",
            Self::Fedora => "fedora",
            Self::Ubuntu => "ubuntu",
            Self::Debian => "debian",
        }
    }

    pub fn image_name(&self) -> &'static str {
        match self {
            Self::ArchLinux => "docker.io/library/archlinux:latest",
            Self::Fedora => "registry.fedoraproject.org/fedora:latest",
            Self::Ubuntu => "docker.io/library/ubuntu:latest",
            Self::Debian => "docker.io/library/debian:latest",
        }
    }

    pub fn package_manager_name(&self) -> &'static str {
        match self {
            Self::ArchLinux => "pacman",
            Self::Fedora => "dnf",
            Self::Ubuntu | Self::Debian => "apt",
        }
    }

    pub fn install_command(&self, pkg: &str) -> Vec<String> {
        match self {
            Self::ArchLinux => vec![
                "pacman".to_string(),
                "-Sy".to_string(),
                "--noconfirm".to_string(),
                pkg.to_string(),
            ],
            Self::Fedora => vec![
                "dnf".to_string(),
                "install".to_string(),
                "-y".to_string(),
                pkg.to_string(),
            ],
            Self::Ubuntu | Self::Debian => vec![
                "sh".to_string(),
                "-c".to_string(),
                format!("apt-get update && apt-get install -y {}", pkg),
            ],
        }
    }

    pub fn remove_command(&self, pkg: &str) -> Vec<String> {
        match self {
            Self::ArchLinux => vec![
                "pacman".to_string(),
                "-Rns".to_string(),
                "--noconfirm".to_string(),
                pkg.to_string(),
            ],
            Self::Fedora => vec![
                "dnf".to_string(),
                "remove".to_string(),
                "-y".to_string(),
                pkg.to_string(),
            ],
            Self::Ubuntu | Self::Debian => vec![
                "apt-get".to_string(),
                "remove".to_string(),
                "-y".to_string(),
                pkg.to_string(),
            ],
        }
    }

    pub fn update_command(&self) -> Vec<String> {
        match self {
            Self::ArchLinux => vec![
                "pacman".to_string(),
                "-Syu".to_string(),
                "--noconfirm".to_string(),
            ],
            Self::Fedora => vec!["dnf".to_string(), "upgrade".to_string(), "-y".to_string()],
            Self::Ubuntu | Self::Debian => vec![
                "sh".to_string(),
                "-c".to_string(),
                "apt-get update && apt-get upgrade -y".to_string(),
            ],
        }
    }

    pub fn search_command(&self, pkg: &str) -> Vec<String> {
        match self {
            Self::ArchLinux => vec![
                "pacman".to_string(),
                "-Ss".to_string(),
                pkg.to_string(),
            ],
            Self::Fedora => vec![
                "dnf".to_string(),
                "search".to_string(),
                pkg.to_string(),
            ],
            Self::Ubuntu | Self::Debian => vec![
                "apt-cache".to_string(),
                "search".to_string(),
                pkg.to_string(),
            ],
        }
    }

    pub fn availability_check_command(&self, pkg: &str) -> Vec<String> {
        match self {
            Self::ArchLinux => vec![
                "pacman".to_string(),
                "-Si".to_string(),
                pkg.to_string(),
            ],
            Self::Fedora => vec![
                "dnf".to_string(),
                "list".to_string(),
                pkg.to_string(),
            ],
            Self::Ubuntu | Self::Debian => vec![
                "apt-cache".to_string(),
                "show".to_string(),
                pkg.to_string(),
            ],
        }
    }
}
