// Common utility functions used across command modules

pub fn get_pretty_name(distro: &str) -> &'static str {
    match distro {
        "ubuntu" => "Ubuntu",
        "debian" => "Debian",
        "fedora" => "Fedora",
        "archlinux" | "arch" => "Arch Linux",
        other => other,
    }
}
