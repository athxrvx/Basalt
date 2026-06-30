//! # basalt-state
//!
//! Persistence layer for Basalt.
//!
//! Manages a local SQLite database (via `sqlx`) that tracks two things:
//!
//! - **Installed packages** \u2014 which packages have been installed in which
//!   distro containers, including their source repository and install timestamp.
//! - **Merged items** \u2014 CLI wrappers and GUI desktop entries that have been
//!   exposed onto the host, along with their type (`cli` | `gui`), origin
//!   distro, and host filesystem path.
//!
//! The database is created automatically at first use under
//! `~/.local/share/basalt/state.db`.

use anyhow::Result;
use sqlx::{sqlite::SqliteConnectOptions, Row, SqlitePool};

pub struct StateDb {
    pool: SqlitePool,
}

pub struct InstalledPackage {
    pub package: String,
    pub distro: String,
    pub source: String,
    pub timestamp: String,
}

pub struct MergedItem {
    pub name: String,
    pub item_type: String, // "cli" | "gui"
    pub distro: String,
    pub host_path: String,
}

impl StateDb {
    pub async fn new(db_path: &str) -> Result<Self> {
        let parent_dir = std::path::Path::new(db_path)
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Invalid DB path"))?;
        std::fs::create_dir_all(parent_dir)?;

        let options = SqliteConnectOptions::new()
            .filename(db_path)
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(options).await?;

        // Run migrations
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS installed_packages (
                package TEXT NOT NULL,
                distro TEXT NOT NULL,
                source TEXT NOT NULL,
                timestamp DATETIME DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (package, distro)
            );"
        ).execute(&pool).await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS merged_items (
                name TEXT PRIMARY KEY,
                type TEXT NOT NULL,
                distro TEXT NOT NULL,
                host_path TEXT NOT NULL
            );"
        ).execute(&pool).await?;

        Ok(Self { pool })
    }

    pub async fn add_package(&self, package: &str, distro: &str, source: &str) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO installed_packages (package, distro, source) VALUES (?, ?, ?)"
        )
        .bind(package)
        .bind(distro)
        .bind(source)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn remove_package(&self, package: &str, distro: &str) -> Result<()> {
        sqlx::query(
            "DELETE FROM installed_packages WHERE package = ? AND distro = ?"
        )
        .bind(package)
        .bind(distro)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_package_distro(&self, package: &str) -> Result<Vec<String>> {
        let rows = sqlx::query("SELECT distro FROM installed_packages WHERE package = ?")
            .bind(package)
            .fetch_all(&self.pool)
            .await?;
        let distros = rows.into_iter().map(|r| r.get::<String, _>(0)).collect();
        Ok(distros)
    }

    pub async fn get_all_packages(&self) -> Result<Vec<InstalledPackage>> {
        let rows = sqlx::query("SELECT package, distro, source, timestamp FROM installed_packages")
            .fetch_all(&self.pool)
            .await?;
        let pkgs = rows.into_iter().map(|r| InstalledPackage {
            package: r.get(0),
            distro: r.get(1),
            source: r.get(2),
            timestamp: r.get(3),
        }).collect();
        Ok(pkgs)
    }

    pub async fn add_merged(&self, name: &str, item_type: &str, distro: &str, host_path: &str) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO merged_items (name, type, distro, host_path) VALUES (?, ?, ?, ?)"
        )
        .bind(name)
        .bind(item_type)
        .bind(distro)
        .bind(host_path)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn remove_merged(&self, name: &str) -> Result<()> {
        sqlx::query("DELETE FROM merged_items WHERE name = ?")
            .bind(name)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_merged(&self, name: &str) -> Result<Option<MergedItem>> {
        let row = sqlx::query("SELECT name, type, distro, host_path FROM merged_items WHERE name = ?")
            .bind(name)
            .fetch_optional(&self.pool)
            .await?;
        
        if let Some(r) = row {
            Ok(Some(MergedItem {
                name: r.get(0),
                item_type: r.get(1),
                distro: r.get(2),
                host_path: r.get(3),
            }))
        } else {
            Ok(None)
        }
    }

    pub async fn get_all_merged(&self) -> Result<Vec<MergedItem>> {
        let rows = sqlx::query("SELECT name, type, distro, host_path FROM merged_items")
            .fetch_all(&self.pool)
            .await?;
        let items = rows.into_iter().map(|r| MergedItem {
            name: r.get(0),
            item_type: r.get(1),
            distro: r.get(2),
            host_path: r.get(3),
        }).collect();
        Ok(items)
    }
}
