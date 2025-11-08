use std::process::Command;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

pub fn run_adb_command(args: &[&str]) -> Result<String> {
    let output = Command::new("adb")
        .args(args)
        .output()?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(anyhow!(String::from_utf8_lossy(&output.stderr).trim().to_string()))
    }
}

pub fn get_device_model() -> Result<String> {
    run_adb_command(&["shell", "getprop", "ro.product.model"])
}

pub fn get_android_version() -> Result<String> {
    run_adb_command(&["shell", "getprop", "ro.build.version.release"])
}

pub fn get_sdk_version() -> Result<String> {
    run_adb_command(&["shell", "getprop", "ro.build.version.sdk"])
}

pub fn get_serial_number() -> Result<String> {
    run_adb_command(&["get-serialno"])
}

pub fn get_battery_info() -> Result<String> {
    let output = run_adb_command(&["shell", "dumpsys", "battery"])?;
    let level = output
        .lines()
        .find(|line| line.trim().starts_with("level:"))
        .map(|line| line.split(':').nth(1).unwrap_or("").trim())
        .unwrap_or("N/A");

    let status_num = output
        .lines()
        .find(|line| line.trim().starts_with("status:"))
        .map(|line| line.split(':').nth(1).unwrap_or("").trim())
        .unwrap_or("0");

    let status = match status_num {
        "2" => "Charging",
        "3" => "Discharging",
        "4" => "Not charging",
        "5" => "Full",
        _ => "Unknown",
    };

    Ok(format!("{}% ({})", level, status))
}

pub fn list_all_packages() -> Result<Vec<String>> {
    let output = run_adb_command(&["shell", "pm", "list", "packages"])?;
    Ok(output.lines().map(|line| line.trim_start_matches("package:").to_string()).collect())
}

pub fn list_user_packages() -> Result<Vec<String>> {
    let output = run_adb_command(&["shell", "pm", "list", "packages", "-3"])?;
    Ok(output.lines().map(|line| line.trim_start_matches("package:").to_string()).collect())
}

pub fn list_system_packages() -> Result<Vec<String>> {
    let output = run_adb_command(&["shell", "pm", "list", "packages", "-s"])?;
    Ok(output.lines().map(|line| line.trim_start_matches("package:").to_string()).collect())
}

pub fn list_disabled_packages() -> Result<Vec<String>> {
    let output = run_adb_command(&["shell", "pm", "list", "packages", "-d"])?;
    Ok(output.lines().map(|line| line.trim_start_matches("package:").to_string()).collect())
}


pub fn uninstall_package(package_name: &str) -> Result<String> {
    run_adb_command(&["uninstall", package_name])
}

pub fn clear_package_data(package_name: &str) -> Result<String> {
    run_adb_command(&["shell", "pm", "clear", package_name])
}

pub fn disable_package(package_name: &str) -> Result<String> {
    run_adb_command(&["shell", "pm", "disable-user", "--user", "0", package_name])
}

pub fn enable_package(package_name: &str) -> Result<String> {
    run_adb_command(&["shell", "pm", "enable", package_name])
}

// Shell access functions
pub fn shell_command(command: &str) -> Result<String> {
    run_adb_command(&["shell", command])
}

pub fn get_package_info(package_name: &str) -> Result<PackageInfo> {
    let version = get_package_version(package_name)?;
    let size = get_package_size(package_name)?;
    let permissions = get_package_permissions(package_name)?;
    
    Ok(PackageInfo {
        name: package_name.to_string(),
        version,
        size,
        permissions,
        install_date: "N/A".to_string(), // TODO: Implement install date extraction
        last_used: "N/A".to_string(), // TODO: Implement last used extraction
    })
}

fn get_package_version(package_name: &str) -> Result<String> {
    let output = run_adb_command(&["shell", "dumpsys", "package", package_name])?;
    for line in output.lines() {
        if line.trim().starts_with("versionName=") {
            return Ok(line.split('=').nth(1).unwrap_or("Unknown").to_string());
        }
    }
    Ok("Unknown".to_string())
}

fn get_package_size(package_name: &str) -> Result<u64> {
    let output = run_adb_command(&["shell", "pm", "path", package_name])?;
    if let Some(path_line) = output.lines().next() {
        // Remove the "package:" prefix to get the actual file path
        let path = path_line.trim().strip_prefix("package:").unwrap_or(path_line);
        let size_output = run_adb_command(&["shell", "stat", "-c", "%s", path])?;
        Ok(size_output.trim().parse().unwrap_or(0))
    } else {
        Ok(0)
    }
}

fn get_package_permissions(package_name: &str) -> Result<Vec<String>> {
    let output = run_adb_command(&["shell", "dumpsys", "package", package_name])?;
    let mut permissions = Vec::new();
    let mut in_permissions = false;
    
    for line in output.lines() {
        let line = line.trim();
        if line.starts_with("declared permissions:") {
            in_permissions = true;
            continue;
        }
        if in_permissions {
            if line.is_empty() || !line.starts_with(" ") {
                break;
            }
            if let Some(permission) = line.split(':').next() {
                let permission = permission.trim().to_string();
                if !permission.is_empty() && !permissions.contains(&permission) {
                    permissions.push(permission);
                }
            }
        }
    }
    
    Ok(permissions)
}

// Quick shell commands
pub fn quick_logcat(filter: Option<&str>) -> Result<String> {
    let cmd = if let Some(filter) = filter {
        format!("logcat -s {} -d -t 50", filter) // -d for dump, -t 50 for last 50 lines
    } else {
        "logcat -d -t 50".to_string() // -d for dump, -t 50 for last 50 lines
    };
    shell_command(&cmd)
}

pub fn quick_dumpsys(service: &str) -> Result<String> {
    shell_command(&format!("dumpsys {}", service))
}

pub fn get_running_processes() -> Result<Vec<ProcessInfo>> {
    let output = shell_command("ps -A -o PID,NAME,CMD")?;
    let mut processes = Vec::new();
    
    for line in output.lines().skip(1) { // Skip header
        let parts: Vec<&str> = line.trim().split_whitespace().collect();
        if parts.len() >= 3 {
            processes.push(ProcessInfo {
                pid: parts[0].parse().unwrap_or(0),
                name: parts[1].to_string(),
                command: parts[2..].join(" "),
            });
        }
    }
    
    Ok(processes)
}

// Data structures for enhanced package information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageInfo {
    pub name: String,
    pub version: String,
    pub size: u64,
    pub permissions: Vec<String>,
    pub install_date: String,
    pub last_used: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub command: String,
}
