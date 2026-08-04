//! # basalt-runtime
//!
//! Container runtime abstraction for Basalt.
//!
//! Defines the [`ContainerRuntime`] trait and provides [`PodmanRuntime`] as its
//! primary implementation. All container lifecycle operations (create, start,
//! stop, exec) go through this layer, keeping `basalt-core` decoupled from
//! Podman specifics.
//!
//! ## Container naming
//!
//! Basalt containers are named `basalt-<distro>` (e.g. `basalt-ubuntu`). They
//! run as rootless Podman containers using `--userns=keep-id` so that your
//! `$HOME` bind-mount has correct ownership inside the container.
//!
//! ## Display integration
//!
//! Containers are created with X11, Wayland, DRI, and D-Bus socket passthrough
//! so GUI applications work out-of-the-box without extra configuration.

use anyhow::{Result, anyhow};
use basalt_registry::DistroType;
use std::process::{Command, Stdio};

pub trait ContainerRuntime {
    fn ensure_running(&self, distro: &str) -> Result<String>;
    fn exec(&self, container: &str, cmd: &[String]) -> Result<()>;
    fn exec_with_user(
        &self,
        container: &str,
        cmd: &[String],
        user: Option<&str>,
        interactive: bool,
    ) -> Result<()>;
    fn exec_output(&self, container: &str, cmd: &[String], user: Option<&str>) -> Result<String>;
    fn is_running(&self, container: &str) -> Result<bool>;
    fn create_container(&self, distro: &str) -> Result<()>;
    fn exists(&self, container: &str) -> Result<bool>;
    fn list_containers(&self) -> Result<Vec<(String, String)>>; // (container name, status)
    fn start_container(&self, container: &str) -> Result<()>;
    fn stop_container(&self, container: &str) -> Result<()>;
    fn restart_container(&self, container: &str) -> Result<()>;
}

pub struct PodmanRuntime;

impl PodmanRuntime {
    pub fn new() -> Self {
        Self
    }

    fn get_user_info(&self) -> Result<(String, String, String)> {
        // Returns (username, uid, home)
        let uid_out = Command::new("id").arg("-u").output()?;
        let uid = String::from_utf8_lossy(&uid_out.stdout).trim().to_string();

        let user_out = Command::new("id").arg("-un").output()?;
        let username = String::from_utf8_lossy(&user_out.stdout).trim().to_string();

        let home = std::env::var("HOME").or_else(|_| {
            let home_out = Command::new("getent").args(&["passwd", &username]).output();
            if let Ok(out) = home_out {
                let stdout_str = String::from_utf8_lossy(&out.stdout);
                let fields: Vec<&str> = stdout_str.split(':').collect();
                if fields.len() >= 6 {
                    return Ok(fields[5].to_string());
                }
            }
            anyhow::bail!("Could not resolve HOME directory")
        })?;

        Ok((username, uid, home))
    }

    fn generate_setup_script(&self, username: &str, uid: &str, home: &str) -> String {
        // This script runs as root inside the container to set up the user environment
        format!(
            r#"#!/bin/sh
set -e

# Create the user with the same UID/GID as the host
if ! id -u "{username}" >/dev/null 2>&1; then
    groupadd -g {uid} {username} 2>/dev/null || true
    useradd -u {uid} -g {uid} -d {home} -m -s /bin/bash {username} 2>/dev/null || true
else
    # User exists, ensure home directory is correct
    usermod -d {home} {username} 2>/dev/null || true
fi

# Ensure home directory exists and has correct ownership
mkdir -p {home}
chown -R {uid}:{uid} {home} 2>/dev/null || true

# Set up passwordless sudo for the user
echo "{username} ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/basalt-{username}
chmod 440 /etc/sudoers.d/basalt-{username}

# Ensure sudo is installed
if command -v apt-get >/dev/null 2>&1; then
    apt-get update -qq && apt-get install -y -qq sudo >/dev/null 2>&1 || true
elif command -v dnf >/dev/null 2>&1; then
    dnf install -y sudo >/dev/null 2>&1 || true
elif command -v pacman >/dev/null 2>&1; then
    pacman -Sy --noconfirm sudo >/dev/null 2>&1 || true
fi

# Set up environment variables for the user
echo "export HOME={home}" >> /etc/profile.d/basalt.sh
echo "export USER={username}" >> /etc/profile.d/basalt.sh
echo "export LOGNAME={username}" >> /etc/profile.d/basalt.sh
chmod +x /etc/profile.d/basalt.sh

# Ensure the user can access X11/Wayland
if [ -n "$DISPLAY" ]; then
    xhost +local: >/dev/null 2>&1 || true
fi
"#
        )
    }
}

impl ContainerRuntime for PodmanRuntime {
    fn ensure_running(&self, distro: &str) -> Result<String> {
        let container = format!("basalt-{}", distro);
        if !self.exists(&container)? {
            self.create_container(distro)?;
        }
        if !self.is_running(&container)? {
            self.start_container(&container)?;
        }
        Ok(container)
    }

    fn exec(&self, container: &str, cmd: &[String]) -> Result<()> {
        // Run as default user, interactive by default
        self.exec_with_user(container, cmd, None, true)
    }

    fn exec_with_user(
        &self,
        container: &str,
        cmd: &[String],
        user: Option<&str>,
        interactive: bool,
    ) -> Result<()> {
        let mut args = vec!["exec".to_string()];
        if interactive {
            args.push("-it".to_string());
        }
        if user != Some("root") {
            if let Ok((_, _, home)) = self.get_user_info() {
                args.push("-e".to_string());
                args.push(format!("HOME={}", home));
            }
        }
        if let Some(u) = user {
            args.push("--user".to_string());
            args.push(u.to_string());
        }
        args.push(container.to_string());
        args.extend(cmd.iter().cloned());

        let mut command = Command::new("podman");
        command.args(&args);

        if interactive {
            command
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit());
            let status = command.status()?;
            if !status.success() {
                return Err(anyhow!(
                    "Command inside container failed with status: {:?}",
                    status.code()
                ));
            }
        } else {
            use std::io::{BufRead, BufReader};

            command.stdout(Stdio::piped()).stderr(Stdio::piped());

            let mut child = command.spawn()?;

            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| anyhow!("Failed to capture stdout"))?;
            let stderr = child
                .stderr
                .take()
                .ok_or_else(|| anyhow!("Failed to capture stderr"))?;

            // Set up spinner
            let spinner = indicatif::ProgressBar::new_spinner();
            let style = indicatif::ProgressStyle::default_spinner()
                .tick_chars("|/-\\")
                .template("[{spinner}] {msg}");
            if let Ok(s) = style {
                spinner.set_style(s);
            }
            spinner.set_message("Initializing task inside container...");
            spinner.enable_steady_tick(std::time::Duration::from_millis(80));

            // Background thread to read stderr
            let stderr_handle = std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut buf = String::new();
                let mut logs = Vec::new();
                while let Ok(n) = reader.read_line(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    logs.push(buf.clone());
                    buf.clear();
                }
                logs
            });

            // Main thread reads stdout line-by-line and updates spinner
            let mut stdout_logs = Vec::new();
            let reader = BufReader::new(stdout);
            for line_res in reader.lines() {
                if let Ok(line) = line_res {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        stdout_logs.push(line.clone());

                        // Parse package manager keywords
                        let msg = if trimmed.starts_with("Get:") || trimmed.contains("Downloading")
                        {
                            format!("Downloading: {}", trimmed)
                        } else if trimmed.starts_with("Unpacking") || trimmed.contains("unpacking")
                        {
                            format!("Unpacking: {}", trimmed)
                        } else if trimmed.starts_with("Setting up")
                            || trimmed.contains("Installing")
                            || trimmed.contains("installing")
                        {
                            format!("Installing: {}", trimmed)
                        } else if trimmed.starts_with("Removing") || trimmed.contains("removing") {
                            format!("Removing: {}", trimmed)
                        } else if trimmed.contains("upgraded")
                            && trimmed.contains("newly installed")
                        {
                            format!("Applying changes: {}", trimmed)
                        } else if trimmed.contains("Fetch") || trimmed.contains("Retrieving") {
                            format!("Retrieving: {}", trimmed)
                        } else {
                            trimmed.to_string()
                        };

                        let truncated_msg = if msg.len() > 65 {
                            format!("{}...", &msg[..62])
                        } else {
                            msg
                        };
                        spinner.set_message(truncated_msg);
                    }
                }
            }

            let status = child.wait()?;
            let stderr_logs = stderr_handle.join().unwrap_or_default();
            spinner.finish_and_clear();

            if !status.success() {
                eprintln!(
                    "\nERROR: Command execution failed inside container '{}'.",
                    container
                );
                if !stdout_logs.is_empty() {
                    eprintln!("\nLast stdout logs:");
                    let start_idx = stdout_logs.len().saturating_sub(15);
                    for l in &stdout_logs[start_idx..] {
                        eprintln!("  {}", l);
                    }
                }
                if !stderr_logs.is_empty() {
                    eprintln!("\nStderr logs:");
                    let start_idx = stderr_logs.len().saturating_sub(15);
                    for l in &stderr_logs[start_idx..] {
                        eprintln!("  {}", l);
                    }
                }
                return Err(anyhow!("Command failed with status: {:?}", status.code()));
            }
        }
        Ok(())
    }

    fn exec_output(&self, container: &str, cmd: &[String], user: Option<&str>) -> Result<String> {
        let mut args = vec!["exec".to_string()];
        if user != Some("root") {
            if let Ok((_, _, home)) = self.get_user_info() {
                args.push("-e".to_string());
                args.push(format!("HOME={}", home));
            }
        }
        if let Some(u) = user {
            args.push("--user".to_string());
            args.push(u.to_string());
        }
        args.push(container.to_string());
        args.extend(cmd.iter().cloned());

        let output = Command::new("podman").args(&args).output()?;

        if !output.status.success() {
            return Err(anyhow!(
                "Command output execution failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn is_running(&self, container: &str) -> Result<bool> {
        let output = Command::new("podman")
            .args(&["inspect", "-f", "{{.State.Running}}", container])
            .output()?;
        if !output.status.success() {
            return Ok(false);
        }
        let out_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok(out_str == "true")
    }

    fn exists(&self, container: &str) -> Result<bool> {
        let status = Command::new("podman")
            .args(&["inspect", container])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        Ok(status.success())
    }

    fn create_container(&self, distro: &str) -> Result<()> {
        let distro_type = DistroType::from_str(distro)
            .ok_or_else(|| anyhow("Unknown or unsupported distro: {}", distro))?;

        let container_name = format!("basalt-{}", distro);
        let image = distro_type.image_name();

        println!(
            "Initializing container '{}' using image '{}'...",
            container_name, image
        );
        println!("Please wait while Podman configures the sandbox environment...");

        let (username, uid, home) = self.get_user_info()?;

        // Create the container with a setup script that creates the user and configures sudo
        let setup_script = self.generate_setup_script(&username, &uid, &home);

        let mut args = vec![
            "create".to_string(),
            "--name".to_string(),
            container_name.clone(),
            "--userns=keep-id".to_string(),
            "--net=host".to_string(),
            "--ipc=host".to_string(),
            "-v".to_string(),
            "/tmp/.X11-unix:/tmp/.X11-unix:ro".to_string(),
            "-e".to_string(),
            "DISPLAY".to_string(),
            "-e".to_string(),
            format!("BASALT_USER={}", username),
            "-e".to_string(),
            format!("BASALT_UID={}", uid),
            "-e".to_string(),
            format!("BASALT_HOME={}", home),
        ];

        if let Ok(wayland_display) = std::env::var("WAYLAND_DISPLAY") {
            args.push("-e".to_string());
            args.push(format!("WAYLAND_DISPLAY={}", wayland_display));
        }
        if let Ok(xdg_runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
            args.push("-e".to_string());
            args.push(format!("XDG_RUNTIME_DIR={}", xdg_runtime_dir));
            args.push("-v".to_string());
            args.push(format!("{}:{}", xdg_runtime_dir, xdg_runtime_dir));
        } else {
            // Fallback for Wayland/Pipewire inside standard user run directory
            let run_user = format!("/run/user/{}", uid);
            if std::path::Path::new(&run_user).exists() {
                args.push("-e".to_string());
                args.push(format!("XDG_RUNTIME_DIR={}", run_user));
                args.push("-v".to_string());
                args.push(format!("{}:{}", run_user, run_user));
            }
        }

        if let Ok(dbus_addr) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
            args.push("-e".to_string());
            args.push(format!("DBUS_SESSION_BUS_ADDRESS={}", dbus_addr));
        }

        if std::path::Path::new("/dev/dri").exists() {
            args.push("-v".to_string());
            args.push("/dev/dri:/dev/dri".to_string());
        }

        args.push("-v".to_string());
        args.push(format!("{}:{}", home, home));

        // Use an entrypoint that runs the setup script then starts sleep infinity
        args.push(image.to_string());
        args.push("sh".to_string());
        args.push("-c".to_string());
        args.push(format!("{}\nexec sleep infinity", setup_script));

        let status = Command::new("podman").args(&args).status()?;

        if !status.success() {
            return Err(anyhow(
                "Failed to create Podman container {}",
                container_name,
            ));
        }

        println!("Container '{}' created successfully.", container_name);
        Ok(())
    }

    fn list_containers(&self) -> Result<Vec<(String, String)>> {
        let output = Command::new("podman")
            .args(&["ps", "-a", "--format", "{{.Names}}|{{.State}}"])
            .output()?;
        let out_str = String::from_utf8_lossy(&output.stdout);
        let mut containers = Vec::new();
        for line in out_str.lines() {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() == 2 {
                let name = parts[0].to_string();
                if name.starts_with("basalt-") {
                    containers.push((name, parts[1].to_string()));
                }
            }
        }
        Ok(containers)
    }

    fn start_container(&self, container: &str) -> Result<()> {
        let status = Command::new("podman")
            .args(&["start", container])
            .status()?;
        if !status.success() {
            return Err(anyhow!("Failed to start container {}", container));
        }
        Ok(())
    }

    fn stop_container(&self, container: &str) -> Result<()> {
        let status = Command::new("podman").args(&["stop", container]).status()?;
        if !status.success() {
            return Err(anyhow!("Failed to stop container {}", container));
        }
        Ok(())
    }

    fn restart_container(&self, container: &str) -> Result<()> {
        let status = Command::new("podman")
            .args(&["restart", container])
            .status()?;
        if !status.success() {
            return Err(anyhow!("Failed to restart container {}", container));
        }
        Ok(())
    }
}
