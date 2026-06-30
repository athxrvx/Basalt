# Basalt

> Just a rock-solid package manager.

Basalt is a multi-distribution Linux package manager that lets you install packages from any Linux distribution (Arch, Ubuntu, Debian, Fedora) into isolated [Podman](https://podman.io) containers, and seamlessly expose them onto your host system.

Run `ranger` from an Ubuntu container. Install a Fedora-only tool. Use an AUR package on Debian. All without touching your host's package manager.

---

## How it works

Each enabled distro runs as a rootless Podman container (`basalt-ubuntu`, `basalt-archlinux`, etc.) kept alive with `sleep infinity`. Basalt manages the full lifecycle:

- **Install** — resolves the right container, installs the package with the distro's native package manager, and records it in a local SQLite database.
- **Merge** — creates a thin shell wrapper in `~/.local/share/basalt/bin/` (for CLI tools) or a `.desktop` file in `~/.local/share/applications/` (for GUI apps) so the package is accessible from the host.
- **Unmerge** — removes the wrappers and desktop entries.

No root. No changes to the host package manager. Containers share your `$HOME` directory.

---

## Requirements

- [Podman](https://podman.io) (rootless mode)
- Rust toolchain (`cargo`) — for building from source

---

## Installation

```bash
git clone https://github.com/yourname/basalt
cd basalt
./install
```

The `install` script builds a release binary and places it at `~/.local/bin/basalt`.

Run `basalt init` once to configure which distros to enable and set up your containers.

> **Shell PATH**: After init, make sure `~/.local/share/basalt/bin` is in your `$PATH` so merged tools are accessible. Basalt will add this automatically to `~/.bashrc` / `~/.zshrc` during init.

---

## Usage

```
basalt init                       Interactive first-time setup
basalt install <pkg>              Install a package (prompts for distro if ambiguous)
basalt install <pkg> -d ubuntu    Install into a specific distro container
basalt remove <pkg>               Remove a package
basalt search <pkg>               Search across all enabled distro containers
basalt update                     Update all enabled containers
basalt run <cmd> [args]           Run a command in its resolved container
basalt run -d <distro> <cmd>      Run a command in a specific container
basalt merge <name>               Expose a CLI tool or GUI app onto the host
basalt unmerge <name>             Remove a host-merged tool
basalt list-merged                List all tools/apps currently merged onto host
basalt shell <distro>             Open an interactive shell inside a container
basalt which <binary>             Find which container provides a binary
basalt status                     Show system state (containers, packages, merges)
basalt doctor                     Diagnose common setup issues
basalt config                     Show current configuration
basalt start/stop/restart <distro> Manage container lifecycle
```

---

## Project structure

```
basalt/
├── basalt-cli/       # CLI entry point — argument parsing & command dispatch
├── basalt-core/      # Business logic — install, merge, init, status, etc.
├── basalt-registry/  # Distro metadata — package manager commands per distro
├── basalt-runtime/   # Container abstraction — Podman integration
├── basalt-shell/     # Host integration — CLI wrappers & .desktop file generation
├── basalt-state/     # Persistence — SQLite state database
└── install           # Build & install script
```

### Crate responsibilities

| Crate | Role |
|---|---|
| `basalt-cli` | Clap-based CLI, routes subcommands to `basalt-core` |
| `basalt-core` | Orchestration layer; owns config, engine state, all user-facing flows |
| `basalt-registry` | Pure data: maps distro names to images and package manager commands |
| `basalt-runtime` | `ContainerRuntime` trait + `PodmanRuntime` implementation |
| `basalt-shell` | Creates/removes wrapper scripts and `.desktop` entries on the host |
| `basalt-state` | Async SQLite via `sqlx`; tracks installed packages and merged items |

---

## Configuration

Config is stored at `~/.config/basalt/config.toml`:

```toml
[global]
mode = "hybrid"           # auto | manual | hybrid
default_distro = "ubuntu"

[distros]
enabled = ["ubuntu", "archlinux"]
```

**Modes:**
- `auto` — always use the default distro, no prompts
- `manual` — always prompt before installing or running
- `hybrid` — auto when unambiguous, prompt on conflicts *(recommended)*

---

## Contributing

The project is structured as a Cargo workspace. To build in dev mode:

```bash
cargo build
```

To run locally without installing:

```bash
cargo run -p basalt -- install htop
```

Each crate is independently testable. Logic belongs in `basalt-core` or the relevant sub-crate; `basalt-cli` should stay thin (parse → dispatch → done).
