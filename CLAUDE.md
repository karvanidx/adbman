# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

**adbman** is a terminal-based Android Debug Bridge (ADB) package manager built with Rust and the ratatui TUI framework. It provides an interactive interface for managing Android applications, packages, and system processes through ADB commands.

## Core Architecture

### Module Structure
- `src/main.rs` - Main application entry point containing the TUI application logic, UI components, and event handling
- `src/adb.rs` - ADB command abstraction layer handling all interactions with the Android device

### Key Components

**Application State (`App` struct in main.rs:48)**
- Device information (model, Android version, SDK version, battery, serial)
- Package management (user, system, disabled packages)
- UI state management (view modes, search, selection, popups)

**Core Enums**
- `ViewMode` (main.rs:20) - Filter modes: All, User, System, Disabled packages
- `Action` (main.rs:23) - Available operations: uninstall, disable, enable, clear, batch operations
- `Popup` (main.rs:38) - UI overlay states: confirmation dialogs, package info, process list, logcat

**ADB Interface (`adb` module)**
- `run_adb_command()` - Core ADB command execution with error handling
- Device info functions: `get_device_model()`, `get_android_version()`, `get_battery_info()`
- Package management: `get_packages()`, `get_user_packages()`, `get_system_packages()`
- App operations: `uninstall_package()`, `disable_package()`, `enable_package()`, `clear_package_cache()`
- System utilities: `get_running_processes()`, `get_logcat()`, `get_package_info()`

## Development Commands

### Building and Running
```bash
# Build the project
cargo build

# Run in development mode
cargo run

# Build for release
cargo build --release

# Run tests
cargo test

# Check code without building
cargo check

# Format code
cargo fmt

# Run linter
cargo clippy
```

## Dependencies

Key external dependencies (Cargo.toml):
- `anyhow` - Error handling
- `clap` - Command-line argument parsing
- `crossterm` - Cross-platform terminal manipulation
- `ratatui` - Terminal UI framework
- `tokio` - Async runtime
- `serde` + `serde_json` - Serialization/deserialization

## ADB Requirements

This application requires Android Debug Bridge (ADB) to be installed and accessible in the system PATH. The device must have USB debugging enabled.

## Application Flow

1. **Initialization** - Connect to device, gather device info, load package lists
2. **Main Loop** - Handle keyboard events, update UI state, render interface
3. **Package Operations** - Execute ADB commands through the abstraction layer
4. **UI Updates** - Refresh package lists and device information after operations

## Key UI Features

- Package filtering by type (user/system/disabled)
- Search functionality with real-time filtering
- Batch operations with multi-select
- Package information display
- Running processes viewer
- Logcat output viewer
- Shell command execution interface