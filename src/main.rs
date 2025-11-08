mod adb;

use anyhow::Result;
use clap::{Parser, Subcommand};
use crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    prelude::*,
    style::{Styled, Stylize}, // Tambahin `Styled` buat ngebenerin `.style()`
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Tabs, Wrap},
};
use std::{collections::HashSet, io, time::Duration};
use adb::{PackageInfo, ProcessInfo};

#[derive(Parser)]
#[command(name = "adbman")]
#[command(about = "A terminal-based Android Debug Bridge (ADB) package manager")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Test ADB connection and list basic device info
    Test,
    /// Run the full TUI application (default)
    Run,
}

const PAGE_SIZE: usize = 10;

#[derive(Debug, Clone)] // Tambahin Debug buat debugging nanti
enum ViewMode { All, User, System, Disabled }

#[derive(Clone, Debug)] // Tambahin Debug buat debugging nanti
enum Action {
    Uninstall(String),
    Disable(String),
    Enable(String),
    Clear(String),
    BatchUninstall(Vec<String>),
    BatchDisable(Vec<String>),
    BatchEnable(Vec<String>),
    ShellCommand(String),
    ShowPackageInfo(String),
    ShowProcesses,
    ShowLogcat(Option<String>),
}

#[derive(Clone)]
enum Popup {
    Hidden,
    ActionResult(String),
    Confirmation { action: Action, selected_yes: bool },
    ShellInput { command: String, cursor_pos: usize },
    PackageInfo { info: PackageInfo },
    ProcessList { processes: Vec<ProcessInfo> },
    Logcat { output: String },
}

#[derive(Clone, Debug)]
struct ShellSession {
    command_history: Vec<String>,
    output_history: Vec<String>,
    current_input: String,
    cursor_position: usize,
    history_position: usize, // For navigating command history
    working_directory: String,
    is_active: bool,
    scroll_offset: usize, // For scrolling through output history
}

impl ShellSession {
    fn new() -> Self {
        Self {
            command_history: Vec::new(),
            output_history: Vec::new(),
            current_input: String::new(),
            cursor_position: 0,
            history_position: 0,
            working_directory: "/".to_string(),
            is_active: false,
            scroll_offset: 0,
        }
    }

    fn add_command(&mut self, command: String, output: String) {
        self.command_history.push(command.clone());
        self.output_history.push(output);
        self.current_input.clear();
        self.cursor_position = 0;
        self.history_position = self.command_history.len();
        // Auto-scroll to bottom when new command is added
        self.scroll_offset = 0;
    }

    fn get_history_up(&mut self) -> Option<&str> {
        if self.history_position > 0 && !self.command_history.is_empty() {
            self.history_position -= 1;
            self.current_input = self.command_history[self.history_position].clone();
            self.cursor_position = self.current_input.len();
            Some(self.current_input.as_str())
        } else {
            None
        }
    }

    fn get_history_down(&mut self) -> Option<&str> {
        if !self.command_history.is_empty() && self.history_position < self.command_history.len() - 1 {
            self.history_position += 1;
            self.current_input = self.command_history[self.history_position].clone();
            self.cursor_position = self.current_input.len();
            Some(self.current_input.as_str())
        } else if !self.command_history.is_empty() && self.history_position == self.command_history.len() - 1 {
            self.history_position += 1;
            self.current_input.clear();
            self.cursor_position = 0;
            None
        } else {
            None
        }
    }

    fn scroll_up(&mut self) {
        if self.scroll_offset < self.output_history.len().saturating_sub(1) {
            self.scroll_offset += 1;
        }
    }

    fn scroll_down(&mut self) {
        if self.scroll_offset > 0 {
            self.scroll_offset -= 1;
        }
    }
}

struct App {
    device_model: String,
    android_version: String,
    sdk_version: String,
    battery_info: String,
    serial_number: String,
    all_packages: Vec<String>,
    user_packages: Vec<String>,
    system_packages: Vec<String>,
    disabled_packages: Vec<String>,
    displayed_packages: Vec<String>,
    view_mode: ViewMode,
    state: ListState,
    running: bool,
    popup: Popup,
    search_query: String,
    search_mode: bool,
    marked_packages: HashSet<String>,
    show_package_details: bool,
    shell_session: ShellSession,
    split_layout: bool, // Whether to show side panel or not
}

impl App {
    fn new() -> Result<App> {
        let mut app = App {
            device_model: adb::get_device_model()?,
            android_version: adb::get_android_version()?,
            sdk_version: adb::get_sdk_version()?,
            battery_info: adb::get_battery_info()?,
            serial_number: adb::get_serial_number()?,
            all_packages: Vec::new(),
            user_packages: Vec::new(),
            system_packages: Vec::new(),
            disabled_packages: Vec::new(),
            displayed_packages: Vec::new(),
            view_mode: ViewMode::User,
            state: ListState::default(),
            running: true,
            popup: Popup::Hidden,
            search_query: String::new(),
            search_mode: false,
            marked_packages: HashSet::new(),
            show_package_details: false,
            shell_session: ShellSession::new(),
            split_layout: false,
        };
        app.refresh_packages()?;
        Ok(app)
    }

    fn refresh_packages(&mut self) -> Result<()> {
        self.all_packages = adb::list_all_packages()?;
        self.user_packages = adb::list_user_packages()?;
        self.system_packages = adb::list_system_packages()?;
        self.disabled_packages = adb::list_disabled_packages()?;
        
        self.all_packages.sort_unstable();
        self.user_packages.sort_unstable();
        self.system_packages.sort_unstable();
        self.disabled_packages.sort_unstable();

        self.update_displayed_packages();
        Ok(())
    }

    fn update_displayed_packages(&mut self) {
        let source_list = match self.view_mode {
            ViewMode::All => &self.all_packages,
            ViewMode::User => &self.user_packages,
            ViewMode::System => &self.system_packages,
            ViewMode::Disabled => &self.disabled_packages,
        };
        
        self.displayed_packages = if self.search_query.is_empty() {
            source_list.clone()
        } else {
            source_list
                .iter()
                .filter(|p| p.to_lowercase().contains(&self.search_query.to_lowercase()))
                .cloned()
                .collect()
        };
        self.reset_selection();
    }

    fn get_selected_package(&self) -> Option<String> {
        self.state.selected().and_then(|i| self.displayed_packages.get(i).cloned())
    }
    
    fn reset_selection(&mut self) {
        let len = self.displayed_packages.len();
        if len == 0 {
            self.state.select(None);
        } else {
            let current_selection = self.state.selected().unwrap_or(0);
            if current_selection >= len {
                self.state.select(Some(0));
            } else {
                self.state.select(Some(current_selection));
            }
        }
    }

    fn change_view(&mut self, view_mode: ViewMode) {
        self.view_mode = view_mode;
        self.update_displayed_packages();
    }

    fn toggle_mark_selected(&mut self) {
        if let Some(package) = self.get_selected_package() {
            if self.marked_packages.contains(&package) {
                self.marked_packages.remove(&package);
            } else {
                self.marked_packages.insert(package);
            }
        }
    }

    fn next(&mut self) {
        let len = self.displayed_packages.len();
        if len == 0 { return; }
        let i = self.state.selected().map_or(0, |i| if i >= len - 1 { 0 } else { i + 1 });
        self.state.select(Some(i));
    }

    fn previous(&mut self) {
        let len = self.displayed_packages.len();
        if len == 0 { return; }
        let i = self.state.selected().map_or(0, |i| if i == 0 { len - 1 } else { i - 1 });
        self.state.select(Some(i));
    }

    fn pagedown(&mut self) {
        let len = self.displayed_packages.len();
        if len == 0 { return; }
        let i = self.state.selected().unwrap_or(0);
        let new_i = (i + PAGE_SIZE).min(len.saturating_sub(1));
        self.state.select(Some(new_i));
    }

    fn pageup(&mut self) {
        if self.displayed_packages.is_empty() { return; }
        let i = self.state.selected().unwrap_or(0);
        let new_i = i.saturating_sub(PAGE_SIZE);
        self.state.select(Some(new_i));
    }

    // Shell-related methods
    fn toggle_shell(&mut self) {
        self.split_layout = !self.split_layout;
        self.shell_session.is_active = self.split_layout;
    }

    fn execute_shell_command(&mut self, command: &str) {
        let cmd_trimmed = command.trim();

        // Handle clear command specially to avoid clearing the entire TUI
        if cmd_trimmed == "clear" || cmd_trimmed == "cls" {
            self.shell_session.command_history.clear();
            self.shell_session.output_history.clear();
            self.shell_session.current_input.clear();
            self.shell_session.cursor_position = 0;
            // Add a clear indication that the shell was cleared
            self.shell_session.add_command(
                command.to_string(),
                "Shell history cleared (TUI preserved)".to_string()
            );
            return;
        }

        match adb::shell_command(command) {
            Ok(output) => {
                // Update working directory if it's a cd command
                if cmd_trimmed.starts_with("cd ") {
                    let new_dir = cmd_trimmed[3..].trim();
                    if !new_dir.is_empty() {
                        self.shell_session.working_directory = new_dir.to_string();
                    }
                }

                let formatted_output = if output.trim().is_empty() {
                    "(no output)".to_string()
                } else {
                    output
                };

                self.shell_session.add_command(command.to_string(), formatted_output);
            },
            Err(e) => {
                self.shell_session.add_command(
                    command.to_string(),
                    format!("Error: {}", e)
                );
            }
        }
    }

    fn send_package_to_shell(&mut self) {
        if let Some(package) = self.get_selected_package() {
            self.shell_session.current_input = package;
            self.shell_session.cursor_position = self.shell_session.current_input.len();
            if !self.split_layout {
                self.toggle_shell();
            }
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command.unwrap_or(Commands::Run) {
        Commands::Test => {
            println!("🔧 Testing ADB connection...");
            test_adb_connection()
        },
        Commands::Run => {
            if let Err(e) = run_tui_app() {
                eprintln!("❌ Error: {}", e);
                if e.to_string().contains("No such device or address") {
                    eprintln!("💡 This application requires a proper terminal (TTY) to run.");
                    eprintln!("   Please ensure you're running this in an interactive terminal session.");
                    eprintln!("   If you're running via SSH, make sure you're not using -T flag.");
                    eprintln!("\n💡 You can test the ADB connection with: cargo run -- test");
                }
                std::process::exit(1);
            }
            Ok(())
        }
    }
}

fn test_adb_connection() -> Result<()> {
    println!("📱 Connecting to device...");

    // Test basic device info
    match adb::get_device_model() {
        Ok(model) => println!("✅ Device model: {}", model),
        Err(e) => {
            println!("❌ Failed to get device model: {}", e);
            return Err(e);
        }
    }

    match adb::get_android_version() {
        Ok(version) => println!("✅ Android version: {}", version),
        Err(e) => println!("⚠️  Failed to get Android version: {}", e),
    }

    match adb::get_sdk_version() {
        Ok(sdk) => println!("✅ SDK version: {}", sdk),
        Err(e) => println!("⚠️  Failed to get SDK version: {}", e),
    }

    match adb::get_serial_number() {
        Ok(serial) => println!("✅ Serial number: {}", serial),
        Err(e) => println!("⚠️  Failed to get serial number: {}", e),
    }

    match adb::get_battery_info() {
        Ok(battery) => println!("✅ Battery info: {}", battery),
        Err(e) => println!("⚠️  Failed to get battery info: {}", e),
    }

    // Test package listing
    println!("\n📦 Testing package listing...");
    let _user_packages = match adb::list_user_packages() {
        Ok(packages) => {
            println!("✅ Found {} user packages", packages.len());
            if !packages.is_empty() {
                println!("   First few packages:");
                for pkg in packages.iter().take(5) {
                    println!("   - {}", pkg);
                }
            }
            packages
        },
        Err(e) => {
            println!("❌ Failed to list user packages: {}", e);
            Vec::new()
        }
    };

    
    println!("\n🎉 ADB connection test completed!");
    println!("💡 To run the full TUI application, use: cargo run -- run");

    Ok(())
}

fn run_tui_app() -> Result<()> {
    // Test ADB connection first
    adb::get_device_model()?;

    // Setup terminal
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new()?;
    let res = run_app(&mut terminal, &mut app);

    // Cleanup
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
    terminal.show_cursor()?;

    if let Err(err) = res {
        return Err(err.into());
    }

    Ok(())
}

fn run_app<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> io::Result<()> {
    while app.running {
        terminal.draw(|f| ui(f, app))?;

        if !event::poll(Duration::from_millis(250))? { continue; }

        if let Event::Key(key) = event::read()? {
            handle_keypress(app, key);
        }
    }
    Ok(())
}

fn handle_keypress(app: &mut App, key: KeyEvent) {
    match app.popup {
        Popup::Confirmation { ref mut selected_yes, .. } => {
            match key.code {
                KeyCode::Char('y' | 'Y') => {
                    *selected_yes = true;
                    handle_action_confirmation(app);
                },
                KeyCode::Enter if *selected_yes => handle_action_confirmation(app),
                KeyCode::Char('n' | 'N') | KeyCode::Esc | KeyCode::Enter => app.popup = Popup::Hidden,
                KeyCode::Left | KeyCode::Right => *selected_yes = !*selected_yes,
                _ => {}
            }
        }
        Popup::ActionResult(_) => {
            app.popup = Popup::Hidden;
        }
        Popup::Hidden if app.search_mode => {
            match key.code {
                KeyCode::Enter | KeyCode::Esc => app.search_mode = false,
                KeyCode::Char(c) => {
                    app.search_query.push(c);
                    app.update_displayed_packages();
                }
                KeyCode::Backspace => {
                    app.search_query.pop();
                    app.update_displayed_packages();
                }
                _ => {}
            }
        }
        // Handle regular package navigation when shell is visible but not active
        Popup::Hidden if app.split_layout && !app.shell_session.is_active => {
            match key.code {
                KeyCode::Char('q') => app.running = false,
                KeyCode::Char('/') => {
                    app.search_mode = true;
                    app.search_query.clear();
                }
                KeyCode::Char('s') => {
                    app.toggle_shell();
                }
                KeyCode::Char('S') => {
                    app.send_package_to_shell();
                }
                KeyCode::Char(' ') => app.toggle_mark_selected(),
                KeyCode::Up => app.previous(),
                KeyCode::Down => app.next(),
                KeyCode::PageUp => app.pageup(),
                KeyCode::PageDown => app.pagedown(),
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::SHIFT) => trigger_batch_action(app, Action::BatchUninstall),
                KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::SHIFT) => trigger_batch_action(app, Action::BatchDisable),
                KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::SHIFT) => trigger_batch_action(app, Action::BatchEnable),
                KeyCode::Char('u') => trigger_single_action(app, Action::Uninstall),
                KeyCode::Char('d') => trigger_single_action(app, Action::Disable),
                KeyCode::Char('e') => trigger_single_action(app, Action::Enable),
                KeyCode::Char('c') => trigger_single_action(app, Action::Clear),
                KeyCode::Char('i') => trigger_single_action(app, Action::ShowPackageInfo),
                KeyCode::Char('p') => handle_single_action_immediate(app, Action::ShowProcesses),
                KeyCode::Char('l') => handle_single_action_immediate(app, Action::ShowLogcat(None)),
                KeyCode::Char('h') => handle_single_action_immediate(app, Action::ShowLogcat(Some("adbman".to_string()))),
                KeyCode::Tab => {
                    // Tab activates shell mode
                    app.shell_session.is_active = true;
                }
                _ => {}
            }
        }
        // Handle shell panel input
        Popup::Hidden if app.shell_session.is_active => {
            match key.code {
                KeyCode::Enter => {
                    let command = app.shell_session.current_input.clone();
                    if !command.trim().is_empty() {
                        app.execute_shell_command(&command);
                    }
                }
                KeyCode::Tab => {
                    // Tab toggles between shell mode and package navigation mode
                    app.shell_session.is_active = !app.shell_session.is_active;
                }
                KeyCode::Esc => {
                    // Esc just clears the input
                    app.shell_session.current_input.clear();
                    app.shell_session.cursor_position = 0;
                }
                KeyCode::Up => {
                    app.shell_session.get_history_up();
                }
                KeyCode::Down => {
                    app.shell_session.get_history_down();
                }
                KeyCode::Left => {
                    if app.shell_session.cursor_position > 0 {
                        app.shell_session.cursor_position -= 1;
                    }
                }
                KeyCode::Right => {
                    if app.shell_session.cursor_position < app.shell_session.current_input.len() {
                        app.shell_session.cursor_position += 1;
                    }
                }
                KeyCode::Char(c) => {
                    app.shell_session.current_input.insert(app.shell_session.cursor_position, c);
                    app.shell_session.cursor_position += 1;
                }
                KeyCode::Backspace => {
                    if app.shell_session.cursor_position > 0 {
                        app.shell_session.cursor_position -= 1;
                        app.shell_session.current_input.remove(app.shell_session.cursor_position);
                    }
                }
                KeyCode::Delete => {
                    if app.shell_session.cursor_position < app.shell_session.current_input.len() {
                        app.shell_session.current_input.remove(app.shell_session.cursor_position);
                    }
                }
                KeyCode::Home => {
                    app.shell_session.cursor_position = 0;
                }
                KeyCode::End => {
                    app.shell_session.cursor_position = app.shell_session.current_input.len();
                }
                KeyCode::PageUp => {
                    app.shell_session.scroll_up();
                }
                KeyCode::PageDown => {
                    app.shell_session.scroll_down();
                }
                // Tab completion could be added here
                _ => {}
            }
        }
        Popup::ShellInput { ref mut command, ref mut cursor_pos } => {
            match key.code {
                KeyCode::Enter => {
                    let cmd = command.clone();
                    app.popup = Popup::Hidden;
                    execute_shell_command(app, &cmd);
                }
                KeyCode::Esc => app.popup = Popup::Hidden,
                KeyCode::Char(c) => {
                    command.insert(*cursor_pos, c);
                    *cursor_pos += 1;
                }
                KeyCode::Backspace => {
                    if *cursor_pos > 0 {
                        command.remove(*cursor_pos - 1);
                        *cursor_pos -= 1;
                    }
                }
                KeyCode::Left => {
                    if *cursor_pos > 0 {
                        *cursor_pos -= 1;
                    }
                }
                KeyCode::Right => {
                    if *cursor_pos < command.len() {
                        *cursor_pos += 1;
                    }
                }
                _ => {}
            }
        }
        Popup::PackageInfo { .. } | Popup::ProcessList { .. } | Popup::Logcat { .. } => {
            match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => app.popup = Popup::Hidden,
                _ => {}
            }
        }
        Popup::Hidden => {
            match key.code {
                KeyCode::Char('q') => app.running = false,
                KeyCode::Char('/') => {
                    app.search_mode = true;
                    app.search_query.clear();
                }
                KeyCode::Down => app.next(),
                KeyCode::Up => app.previous(),
                KeyCode::PageDown => app.pagedown(),
                KeyCode::PageUp => app.pageup(),
                KeyCode::Char('1') => app.change_view(ViewMode::User),
                KeyCode::Char('2') => app.change_view(ViewMode::System),
                KeyCode::Char('3') => app.change_view(ViewMode::Disabled),
                KeyCode::Char('4') => app.change_view(ViewMode::All),
                KeyCode::Char(' ') => app.toggle_mark_selected(),
                KeyCode::Char(c) if key.modifiers == KeyModifiers::SHIFT => {
                     match c {
                        'U' => trigger_batch_action(app, Action::BatchUninstall),
                        'D' => trigger_batch_action(app, Action::BatchDisable),
                        'E' => trigger_batch_action(app, Action::BatchEnable),
                        _ => {}
                    }
                }
                KeyCode::Char('u') => trigger_single_action(app, Action::Uninstall),
                KeyCode::Char('d') => trigger_single_action(app, Action::Disable),
                KeyCode::Char('e') => trigger_single_action(app, Action::Enable),
                KeyCode::Char('c') => trigger_single_action(app, Action::Clear),
                KeyCode::Char('i') => trigger_single_action(app, Action::ShowPackageInfo),
                KeyCode::Char('s') => {
                    app.toggle_shell();
                }
                KeyCode::Char('S') => {
                    app.send_package_to_shell();
                }
                KeyCode::Char('p') => handle_single_action_immediate(app, Action::ShowProcesses),
                KeyCode::Char('l') => handle_single_action_immediate(app, Action::ShowLogcat(None)),
                KeyCode::Char('h') => handle_single_action_immediate(app, Action::ShowLogcat(Some("adbman".to_string()))),
                _ => {}
            }
        }
    }
}

fn trigger_single_action(app: &mut App, action_fn: fn(String) -> Action) {
    if let Some(pkg) = app.get_selected_package() {
        let action = action_fn(pkg);
        match action {
            Action::ShowPackageInfo(_) | Action::ShowProcesses | Action::ShowLogcat(_) => {
                handle_single_action_immediate(app, action);
            }
            _ => {
                app.popup = Popup::Confirmation { action, selected_yes: true };
            }
        }
    }
}

fn execute_shell_command(app: &mut App, command: &str) {
    match adb::shell_command(command) {
        Ok(output) => {
            if output.trim().is_empty() {
                // Show command with "(no output)" indicator
                app.popup = Popup::ActionResult(format!("Command: {}\n(no output)", command));
            } else {
                // Show command and its output
                app.popup = Popup::ActionResult(format!("Command: {}\n\nOutput:\n{}", command, output));
            }
        },
        Err(e) => {
            app.popup = Popup::ActionResult(format!("Command failed: {}\nError: {}", command, e));
        }
    }
}

fn handle_single_action_immediate(app: &mut App, action: Action) {
    match action {
        Action::ShowPackageInfo(ref pkg) => {
            match adb::get_package_info(pkg) {
                Ok(info) => app.popup = Popup::PackageInfo { info },
                Err(e) => app.popup = Popup::ActionResult(format!("Error getting package info:\n{}", e)),
            }
        }
        Action::ShowProcesses => {
            match adb::get_running_processes() {
                Ok(processes) => app.popup = Popup::ProcessList { processes },
                Err(e) => app.popup = Popup::ActionResult(format!("Error getting processes:\n{}", e)),
            }
        }
        Action::ShowLogcat(filter) => {
            match adb::quick_logcat(filter.as_deref()) {
                Ok(output) => app.popup = Popup::Logcat { output },
                Err(e) => app.popup = Popup::ActionResult(format!("Error getting logcat:\n{}", e)),
            }
        }
        _ => {}
    }
}

fn trigger_batch_action(app: &mut App, action_fn: fn(Vec<String>) -> Action) {
    if !app.marked_packages.is_empty() {
        let packages: Vec<String> = app.marked_packages.iter().cloned().collect();
        app.popup = Popup::Confirmation { action: action_fn(packages), selected_yes: true };
    }
}

fn handle_action_confirmation(app: &mut App) {
    if let Popup::Confirmation { action, .. } = app.popup.clone() {
        let result = match action {
            Action::Uninstall(ref pkg) => execute_and_refresh(app, pkg, adb::uninstall_package, "Uninstalled"), // Gunakan `ref` di sini juga
            Action::Disable(ref pkg) => execute_and_refresh(app, pkg, adb::disable_package, "Disabled"),       // Gunakan `ref` di sini juga
            Action::Enable(ref pkg) => execute_and_refresh(app, pkg, adb::enable_package, "Enabled"),         // Gunakan `ref` di sini juga
            Action::Clear(ref pkg) => { // Gunakan `ref` di sini juga
                match adb::clear_package_data(pkg) { // Pass reference `pkg`
                    Ok(msg) => format!("Cleared data for {}:\n{}", pkg, msg), // `pkg` tetep bisa dipake buat format
                    Err(e) => format!("Error clearing data for {}:\n{}", pkg, e), // `pkg` tetep bisa dipake buat format
                }
            }
            Action::BatchUninstall(ref pkgs) => execute_batch_and_refresh(app, pkgs, adb::uninstall_package, "Uninstalled"), // Gunakan `ref` buat ngeborrrow `pkgs`
            Action::BatchDisable(ref pkgs) => execute_batch_and_refresh(app, pkgs, adb::disable_package, "Disabled"),       // Gunakan `ref` buat ngeborrrow `pkgs`
            Action::BatchEnable(ref pkgs) => execute_batch_and_refresh(app, pkgs, adb::enable_package, "Enabled"),         // Gunakan `ref` buat ngeborrrow `pkgs`
            Action::ShellCommand(_) => "Shell command executed".to_string(),
            Action::ShowPackageInfo(_) => "Package information displayed".to_string(),
            Action::ShowProcesses => "Process list displayed".to_string(),
            Action::ShowLogcat(_) => "Logcat output displayed".to_string(),
        };
        app.popup = Popup::ActionResult(result);
        if matches!(action, Action::BatchUninstall(_) | Action::BatchDisable(_) | Action::BatchEnable(_)) {
            app.marked_packages.clear();
        }
    }
}

fn execute_and_refresh(app: &mut App, pkg: &str, adb_fn: fn(&str) -> Result<String>, action_str: &str) -> String {
    match adb_fn(pkg) {
        Ok(msg) => {
            let _ = app.refresh_packages();
            format!("{} {}:\n{}", action_str, pkg, msg)
        }
        Err(e) => format!("Error {} {}:\n{}", action_str, pkg, e),
    }
}

fn execute_batch_and_refresh(app: &mut App, pkgs: &[String], adb_fn: fn(&str) -> Result<String>, action_str: &str) -> String {
    let mut successes = Vec::new();
    let mut failures = Vec::new();
    for pkg in pkgs {
        match adb_fn(pkg) {
            Ok(_) => successes.push(pkg.clone()),
            Err(e) => failures.push(format!("{}: {}", pkg, e)),
        }
    }
    let _ = app.refresh_packages();
    format!(
        "Batch {}:\n\nSuccess ({}):\n{}\n\nFailed ({}):\n{}",
        action_str,
        successes.len(),
        successes.join("\n"),
        failures.len(),
        failures.join("\n")
    )
}


fn ui(f: &mut Frame, app: &mut App) {
    let main_layout = Layout::default()
    .constraints([
        Constraint::Length(3), // Header
                 Constraint::Min(0),    // Content
                 Constraint::Length(3), // Footer
    ])
    .split(f.area());

    let info_line_1 = format!("Model: {} | Android: {} (SDK {})", app.device_model, app.android_version, app.sdk_version);
    let info_line_2 = format!("Serial: {} | Battery: {}", app.serial_number, app.battery_info);
    let header_text = vec![info_line_1.into(), info_line_2.into()];

    let header = Paragraph::new(header_text)
        .block(Block::default().borders(Borders::ALL).title("Device Info"));
    f.render_widget(header, main_layout[0]);

    // Split content area into packages and shell panel if shell is active
    let (packages_area, shell_area) = if app.split_layout {
        let content_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(70), Constraint::Percentage(30)])
        .split(main_layout[1]);
        (content_layout[0], Some(content_layout[1]))
    } else {
        (main_layout[1], None)
    };

    let titles = ["1: User", "2: System", "3: Disabled", "4: All"];
    let index = match app.view_mode {
        ViewMode::User => 0, ViewMode::System => 1, ViewMode::Disabled => 2, ViewMode::All => 3,
    };
    let tabs = Tabs::new(titles).select(index).highlight_style(Style::new().yellow().bold());

    let packages = &app.displayed_packages;
    let items: Vec<ListItem> = packages
    .iter()
    .enumerate()
    .map(|(i, pkg)| {
        let prefix = if app.marked_packages.contains(pkg) { "[x]" } else { "[ ]" };
        ListItem::new(format!("{:<4} {} {}", i + 1, prefix, pkg))
    })
    .collect();

    let list_title = format!("Packages ({})", packages.len());
    let list = List::new(items)
    .block(Block::default().borders(Borders::ALL).title(list_title))
    .highlight_style(Style::new().bg(Color::LightGreen).fg(Color::Black))
    .highlight_symbol(">> ");

    let packages_layout = Layout::default()
    .constraints([Constraint::Length(3), Constraint::Min(0)])
    .split(packages_area);

    f.render_widget(tabs, packages_layout[0]);
    f.render_stateful_widget(list, packages_layout[1], &mut app.state);

    // Render shell panel if active
    if let Some(shell_area) = shell_area {
        render_shell_panel(f, app, shell_area);
    }

    let footer_text = if app.search_mode {
        Line::from(vec!["Search: ".into(), app.search_query.as_str().yellow()])
    } else {
        "SPC: mark | SHIFT+U/D/E: batch | i: info | s: shell | S: send to shell | Tab: toggle shell | p: processes | l: logcat | h: filtered logcat | /: search | q: quit".into()
    };
    let footer = Paragraph::new(footer_text).block(Block::default().borders(Borders::ALL).title("Help"));
    f.render_widget(footer, main_layout[2]);

    if let Popup::Confirmation { action, selected_yes } = &app.popup {
        // PERBAIKAN DI SINI: hapus semua `ref`
        let (action_text, item_info) = match action {
            Action::Uninstall(p) => ("Uninstall", p.clone()),
            Action::Disable(p) => ("Disable", p.clone()),
            Action::Enable(p) => ("Enable", p.clone()),
            Action::Clear(p) => ("Clear data for", p.clone()),
            Action::BatchUninstall(pkgs) => ("Batch Uninstall", format!("{} packages", pkgs.len())),
            Action::BatchDisable(pkgs) => ("Batch Disable", format!("{} packages", pkgs.len())),
            Action::BatchEnable(pkgs) => ("Batch Enable", format!("{} packages", pkgs.len())),
            Action::ShellCommand(cmd) => ("Shell Command", cmd.clone()),
            Action::ShowPackageInfo(pkg) => ("Show Info", pkg.clone()),
            Action::ShowProcesses => ("Show Processes", "running processes".to_string()),
            Action::ShowLogcat(_) => ("Show Logcat", "system logs".to_string()),
        };
        let text = format!("Are you sure you want to {} {}?", action_text, item_info);

        let yes_style = if *selected_yes { Style::new().bg(Color::Green).fg(Color::Black) } else { Style::new() };
        let no_style = if !*selected_yes { Style::new().bg(Color::Red).fg(Color::Black) } else { Style::new() };

        let buttons = Line::from(vec![
            " [ Yes ] ".set_style(yes_style),
                                 " ".into(),
                                 " [ No ] ".set_style(no_style)
        ]).alignment(Alignment::Center);
        let paragraph_text = vec![Line::from(""), text.into(), Line::from(""), buttons];
        let block = Block::default().title("Confirmation").borders(Borders::ALL);
        let area = centered_rect(60, 8, f.area());
        let paragraph = Paragraph::new(paragraph_text).block(block).alignment(Alignment::Center);

        f.render_widget(Clear, area);
        f.render_widget(paragraph, area);

    } else if let Popup::ActionResult(msg) = &app.popup {
        let block = Block::default().title("Result").borders(Borders::ALL);
        let area = centered_rect(60, 40, f.area());
        let paragraph = Paragraph::new(msg.as_str()).block(block).wrap(Wrap { trim: true });
        f.render_widget(Clear, area);
        f.render_widget(paragraph, area);
    } else if let Popup::ShellInput { command, cursor_pos } = &app.popup {
        let block = Block::default().title("Shell Command").borders(Borders::ALL);
        let area = centered_rect(80, 3, f.area());
        
        let input_text = format!("> {}", command);
        let paragraph = Paragraph::new(input_text)
            .block(block)
            .style(Style::default().fg(Color::Yellow));
        
        f.render_widget(Clear, area);
        f.render_widget(paragraph, area);
        
        // Draw cursor
        let cursor_x = area.x + 2 + (*cursor_pos as u16) + 2; // "> " offset
        let cursor_y = area.y + 1;
        f.set_cursor_position(Position::new(cursor_x, cursor_y));
    } else if let Popup::PackageInfo { info } = &app.popup {
        let block = Block::default().title("Package Information").borders(Borders::ALL);
        let area = centered_rect(80, 15, f.area());
        
        let info_text = vec![
            Line::from(format!("Name: {}", info.name)),
            Line::from(format!("Version: {}", info.version)),
            Line::from(format!("Size: {} bytes", info.size)),
            Line::from(format!("Permissions: {}", info.permissions.len())),
            Line::from(""),
            Line::from("Permissions:"),
            Line::from(info.permissions.join(", ")),
        ];
        
        let paragraph = Paragraph::new(info_text)
            .block(block)
            .wrap(Wrap { trim: true });
        
        f.render_widget(Clear, area);
        f.render_widget(paragraph, area);
    } else if let Popup::ProcessList { processes } = &app.popup {
        let block = Block::default().title("Running Processes").borders(Borders::ALL);
        let area = centered_rect(80, 20, f.area());
        
        let header = Line::from("PID     NAME                    COMMAND");
        let mut process_lines = vec![header];
        
        for process in processes.iter().take(15) { // Limit to 15 processes for display
            let line = Line::from(format!("{:<8} {:<24} {}",
                process.pid,
                process.name,
                process.command.chars().take(30).collect::<String>()
            ));
            process_lines.push(line);
        }
        
        let paragraph = Paragraph::new(process_lines)
            .block(block)
            .wrap(Wrap { trim: true });
        
        f.render_widget(Clear, area);
        f.render_widget(paragraph, area);
    } else if let Popup::Logcat { output } = &app.popup {
        let block = Block::default().title("Logcat Output").borders(Borders::ALL);
        let area = centered_rect(80, 20, f.area());
        
        let paragraph = Paragraph::new(output.as_str())
            .block(block)
            .wrap(Wrap { trim: true });
        
        f.render_widget(Clear, area);
        f.render_widget(paragraph, area);
    }
}

fn render_shell_panel(f: &mut Frame, app: &mut App, area: Rect) {
    let shell_layout = Layout::default()
        .constraints([
            Constraint::Length(3), // Current command input
            Constraint::Min(0),    // Command history and output
        ])
        .split(area);

    // Current command input
    let input_text = format!("{}$ {} ",
        app.shell_session.working_directory,
        app.shell_session.current_input
    );
    let shell_title = if app.shell_session.is_active {
            "Shell (ACTIVE) - Tab to switch to packages"
        } else {
            "Shell (INACTIVE) - Tab to activate"
        };

        let input_paragraph = Paragraph::new(input_text)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(shell_title)
                .border_style(if app.shell_session.is_active {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default().fg(Color::Gray)
                })
        )
        .style(if app.shell_session.is_active {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default().fg(Color::Gray)
        });

    f.render_widget(input_paragraph, shell_layout[0]);

    // Set cursor position if shell is active
    if app.shell_session.is_active {
        let cursor_x = shell_layout[0].x + 2 + app.shell_session.working_directory.len() as u16 + 2 + app.shell_session.cursor_position as u16;
        let cursor_y = shell_layout[0].y + 1;
        f.set_cursor_position(Position::new(cursor_x, cursor_y));
    }

    // Command history and output
    let mut history_lines = Vec::new();

    // Add command history with outputs (most recent first, but display oldest first)
    for (i, (cmd, output)) in app.shell_session.command_history.iter().zip(app.shell_session.output_history.iter()).enumerate() {
        history_lines.push(Line::from(format!("$ {}", cmd)).style(Style::default().fg(Color::Green)));
        for line in output.lines() {
            history_lines.push(Line::from(format!("  {}", line)).style(Style::default().fg(Color::Gray)));
        }
        // Add spacing between commands
        if i < app.shell_session.command_history.len() - 1 {
            history_lines.push(Line::from(""));
        }
    }

    // Reverse to show oldest commands at top, newest at bottom
    history_lines.reverse();

    let history_text = if history_lines.is_empty() {
        vec![Line::from("No commands yet. Type a command and press Enter.").style(Style::default().fg(Color::DarkGray))]
    } else {
        history_lines
    };

    let history_paragraph = Paragraph::new(history_text)
        .block(Block::default().borders(Borders::ALL).title(format!("History (PageUp/PageDown to scroll)")))
        .wrap(Wrap { trim: true })
        .scroll(((app.shell_session.scroll_offset as u16), 0));

    f.render_widget(history_paragraph, shell_layout[1]);
}

fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .constraints([
            Constraint::Min((r.height.saturating_sub(height)) / 2),
            Constraint::Length(height),
            Constraint::Min((r.height.saturating_sub(height)) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
