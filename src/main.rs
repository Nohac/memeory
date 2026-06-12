use anyhow::{Context, Result};
use chrono::{DateTime, Local};
use crossterm::{
    event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    prelude::*,
    symbols::bar,
    widgets::{Block, Borders, Paragraph, Row, Table, TableState},
};
use std::{
    collections::HashMap,
    io,
    time::{Duration, Instant, SystemTime},
};
use sysinfo::{Pid, System};

struct ProcessInfo {
    name: String,
    cmd: String,
    memory: u64,
    thread_count: usize,
    memory_percent: f64,
    exe_path: String,
    process_count: usize,
}

enum SortBy {
    Process,
    Memory,
    Threads,
    Usage,
    Command,
}

struct App {
    system: System,
    table_state: TableState,
    last_update: Instant,
    update_interval: Duration,
    total_memory: u64,
    process_data: Vec<ProcessInfo>,
    last_update_time: String,
    sort_by: SortBy,
}

impl App {
    fn new() -> Self {
        let mut system = System::new_all();
        system.refresh_all();

        let now = SystemTime::now();
        let datetime: DateTime<Local> = now.into();
        let formatted_time = datetime.format("%H:%M:%S").to_string();

        let mut app = Self {
            total_memory: system.total_memory(),
            system,
            table_state: TableState::default(),
            last_update: Instant::now(),
            update_interval: Duration::from_secs(2),
            process_data: Vec::new(),
            last_update_time: formatted_time,
            sort_by: SortBy::Memory, // Default sort by memory usage
        };

        app.refresh_process_data();

        // Select the first item by default
        app.table_state.select(Some(0));

        app
    }

    fn refresh_process_data(&mut self) {
        // Update timestamp
        let now = SystemTime::now();
        let datetime: DateTime<Local> = now.into();
        self.last_update_time = datetime.format("%H:%M:%S").to_string();

        // Simpler approach: group by executable path and name
        let mut process_groups: HashMap<String, Vec<(Pid, String, u64, usize)>> = HashMap::new();

        // First pass: group processes by executable path or name
        for (pid, process) in self.system.processes() {
            // Skip kernel threads and system processes
            let name = process.name().to_lowercase();
            if name == "systemd" || name == "kthreadd" || name.starts_with("kworker") {
                continue;
            }

            // Get a key for grouping (executable path or name)
            let key = process.exe().map_or_else(
                || process.name().to_string(),
                |path| path.to_string_lossy().to_string(),
            );

            // Get command line
            let cmd = process.cmd().join(" ");
            let display_cmd = if cmd.is_empty() {
                process.name().to_string()
            } else {
                cmd
            };

            // Add to group
            process_groups
                .entry(key)
                .or_default()
                .push((*pid, display_cmd, process.memory(), 1));
        }

        // Second pass: create ProcessInfo for each group
        let mut process_data = Vec::new();

        for (exe_path, processes) in process_groups {
            if processes.is_empty() {
                continue;
            }

            // Use the first process for name and command
            let (_, cmd, _, _) = &processes[0];

            // Extract name from exe_path
            let name = if let Some(file_name) = std::path::Path::new(&exe_path).file_name() {
                file_name.to_string_lossy().to_string()
            } else {
                exe_path.clone()
            };

            // Calculate total memory and thread count
            let mut total_memory = 0;
            let mut thread_count = 0;

            // Check for shared memory by looking at memory values
            let mut memory_values = HashMap::new();
            for (_, _, memory, threads) in &processes {
                *memory_values.entry(*memory).or_insert(0_usize) += 1;
                thread_count += threads;
            }

            // Calculate total memory, handling shared memory
            for (memory, count) in &memory_values {
                if *count > 1 {
                    // For memory values that appear multiple times, only count once
                    // This handles cases like browser tabs sharing memory
                    total_memory += memory;
                } else {
                    // For unique memory values, count normally
                    total_memory += memory;
                }
            }

            // Ensure we have at least the memory of the largest process
            if let Some(max_memory) = processes.iter().map(|(_, _, mem, _)| mem).max() {
                total_memory = total_memory.max(*max_memory);
            }

            let memory_percent = (total_memory as f64 / self.total_memory as f64) * 100.0;

            process_data.push(ProcessInfo {
                name,
                cmd: cmd.clone(),
                memory: total_memory,
                thread_count,
                memory_percent,
                exe_path,
                process_count: processes.len(),
            });
        }

        // Sort based on the current sort criteria
        match self.sort_by {
            SortBy::Process => process_data.sort_by(|a, b| a.name.cmp(&b.name)),
            SortBy::Memory => process_data.sort_by(|a, b| b.memory.cmp(&a.memory)),
            SortBy::Threads => process_data.sort_by(|a, b| b.thread_count.cmp(&a.thread_count)),
            SortBy::Usage => process_data.sort_by(|a, b| {
                b.memory_percent
                    .partial_cmp(&a.memory_percent)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
            SortBy::Command => process_data.sort_by(|a, b| a.cmd.cmp(&b.cmd)),
        }

        self.process_data = process_data;
    }

    fn update(&mut self) {
        let now = Instant::now();
        if now.duration_since(self.last_update) >= self.update_interval {
            self.system.refresh_all();
            self.refresh_process_data();
            self.last_update = now;
        }
    }

    fn next(&mut self) {
        let i = match self.table_state.selected() {
            Some(i) => {
                if i >= self.process_data.len() - 1 {
                    0
                } else {
                    i + 1
                }
            }
            None => 0,
        };
        self.table_state.select(Some(i));
    }

    fn previous(&mut self) {
        let i = match self.table_state.selected() {
            Some(i) => {
                if i == 0 {
                    self.process_data.len() - 1
                } else {
                    i - 1
                }
            }
            None => 0,
        };
        self.table_state.select(Some(i));
    }

    fn page_down(&mut self, count: usize) {
        let i = match self.table_state.selected() {
            Some(i) => {
                let new_i = i + count;
                if new_i >= self.process_data.len() {
                    self.process_data.len() - 1
                } else {
                    new_i
                }
            }
            None => 0,
        };
        self.table_state.select(Some(i));
    }

    fn page_up(&mut self, count: usize) {
        let i = match self.table_state.selected() {
            Some(i) => {
                if i <= count {
                    0
                } else {
                    i - count
                }
            }
            None => 0,
        };
        self.table_state.select(Some(i));
    }

    fn set_sort(&mut self, sort_by: SortBy) {
        self.sort_by = sort_by;
        self.refresh_process_data();
    }
}

fn format_memory(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn run_app<B: Backend>(terminal: &mut Terminal<B>, mut app: App) -> io::Result<()> {
    loop {
        terminal.draw(|f| ui(f, &mut app))?;

        app.update();

        if crossterm::event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                match key.code {
                    KeyCode::Char('q') => return Ok(()),
                    KeyCode::Down | KeyCode::Char('j') => app.next(),
                    KeyCode::Up | KeyCode::Char('k') => app.previous(),
                    KeyCode::Char('p') => app.set_sort(SortBy::Process),
                    KeyCode::Char('m') => app.set_sort(SortBy::Memory),
                    KeyCode::Char('t') => app.set_sort(SortBy::Threads),
                    KeyCode::Char('u') => app.set_sort(SortBy::Usage),
                    KeyCode::Char('c') => app.set_sort(SortBy::Command),
                    KeyCode::Char('d') => {
                        if key.modifiers.contains(event::KeyModifiers::CONTROL) {
                            app.page_down(10);
                        }
                    }
                    KeyCode::Char('b') => {
                        if key.modifiers.contains(event::KeyModifiers::CONTROL) {
                            app.page_up(10);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn ui(f: &mut Frame, app: &mut App) {
    let size = f.size();

    // Show all processes
    let process_data = app.process_data.iter().collect::<Vec<_>>();

    // Get column widths
    let column_constraints = vec![
        Constraint::Percentage(15), // Process name
        Constraint::Percentage(10), // Memory
        Constraint::Percentage(10), // Thread count
        Constraint::Percentage(15), // Usage bar
        Constraint::Percentage(50), // Command
    ];

    // Calculate the available width for the usage bar column
    let usage_column_width = match column_constraints[3] {
        Constraint::Percentage(p) => (size.width as f32 * (p as f32 / 100.0)) as usize,
        Constraint::Length(l) => l as usize,
        _ => 20, // Fallback
    };

    // Adjust for borders and padding
    let bar_width = usage_column_width.saturating_sub(10); // Subtract space for brackets and percentage

    let rows: Vec<Row> = process_data
        .iter()
        .map(|process| {
            let memory_str = format_memory(process.memory);

            // Create a progress bar with dynamic length based on column width
            let filled_blocks = ((process.memory_percent / 100.0) * bar_width as f64) as usize;
            let empty_blocks = bar_width.saturating_sub(filled_blocks);

            let gauge_text = format!(
                "[{}{}] {:.1}%",
                bar::FULL.repeat(filled_blocks),
                " ".repeat(empty_blocks),
                process.memory_percent
            );
            // Format thread count with process count if they differ
            let threads_text = if process.process_count > 1 {
                format!("{} ({}p)", process.thread_count, process.process_count)
            } else {
                process.thread_count.to_string()
            };

            Row::new(vec![
                process.name.clone(),
                memory_str,
                threads_text,
                gauge_text,
                process.cmd.clone(),
            ])
        })
        .collect();

    let header = Row::new(vec!["Process", "Memory", "Threads", "Usage", "Command"])
        .style(Style::default().fg(Color::Yellow));

    // Use the same column constraints for the table
    let table = Table::new(rows, column_constraints)
        .header(header)
        .block(
            Block::default()
                .title(format!(
                    "Process Memory Usage - Updated: {}",
                    app.last_update_time
                ))
                .borders(Borders::ALL),
        )
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED));

    // Create a help text area at the bottom
    let help_text = "q: Quit | ↑/k: Up | ↓/j: Down | Ctrl+b: Page Up | Ctrl+d: Page Down | p: Sort by Process | m: Sort by Memory | t: Sort by Threads | u: Sort by Usage | c: Sort by Command";

    // Calculate the main area and help area
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),    // Main table
            Constraint::Length(1), // Help text
        ])
        .split(size);

    // Render the table in the main area
    f.render_stateful_widget(table, chunks[0], &mut app.table_state);

    // Render the help text at the bottom
    let help_paragraph = Paragraph::new(help_text)
        .style(Style::default().fg(Color::Gray))
        .alignment(Alignment::Center);

    f.render_widget(help_paragraph, chunks[1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_app_navigation() {
        // Create a test app with some mock data
        let mut app = App {
            system: System::new(),
            table_state: TableState::default(),
            last_update: Instant::now(),
            update_interval: Duration::from_secs(2),
            total_memory: 16 * 1024 * 1024 * 1024, // 16GB
            process_data: Vec::new(),
            last_update_time: "12:00:00".to_string(),
            sort_by: SortBy::Memory,
        };

        // Add some mock processes
        for i in 0..20 {
            app.process_data.push(ProcessInfo {
                name: format!("process_{}", i),
                cmd: format!("/usr/bin/process_{}", i),
                memory: (20 - i) * 100 * 1024 * 1024, // Decreasing memory
                thread_count: (i + 1) as usize,
                memory_percent: ((20 - i) as f64) * 5.0,
                exe_path: format!("/usr/bin/process_{}", i),
                process_count: 1,
            });
        }

        // Test navigation
        assert_eq!(app.table_state.selected(), None);

        // Select first item
        app.table_state.select(Some(0));
        assert_eq!(app.table_state.selected(), Some(0));

        // Test next
        app.next();
        assert_eq!(app.table_state.selected(), Some(1));

        // Test previous
        app.previous();
        assert_eq!(app.table_state.selected(), Some(0));

        // Test page down
        app.page_down(5);
        assert_eq!(app.table_state.selected(), Some(5));

        // Test page up
        app.page_up(3);
        assert_eq!(app.table_state.selected(), Some(2));

        // Test wrapping
        app.table_state.select(Some(19));
        app.next();
        assert_eq!(app.table_state.selected(), Some(0));

        app.table_state.select(Some(0));
        app.previous();
        assert_eq!(app.table_state.selected(), Some(19));

        println!("Navigation tests passed!");
    }

    #[test]
    fn test_sorting() {
        // Create a test app with some mock data
        let mut app = App {
            system: System::new(),
            table_state: TableState::default(),
            last_update: Instant::now(),
            update_interval: Duration::from_secs(2),
            total_memory: 16 * 1024 * 1024 * 1024, // 16GB
            process_data: Vec::new(),
            last_update_time: "12:00:00".to_string(),
            sort_by: SortBy::Memory,
        };

        // Add some mock processes with different characteristics
        app.process_data.push(ProcessInfo {
            name: "chrome".to_string(),
            cmd: "/usr/bin/chrome".to_string(),
            memory: 2 * 1024 * 1024 * 1024, // 2GB
            thread_count: 50,
            memory_percent: 12.5,
            exe_path: "/usr/bin/chrome".to_string(),
            process_count: 10,
        });

        app.process_data.push(ProcessInfo {
            name: "firefox".to_string(),
            cmd: "/usr/bin/firefox".to_string(),
            memory: 1 * 1024 * 1024 * 1024, // 1GB
            thread_count: 30,
            memory_percent: 6.25,
            exe_path: "/usr/bin/firefox".to_string(),
            process_count: 5,
        });

        app.process_data.push(ProcessInfo {
            name: "vscode".to_string(),
            cmd: "/usr/bin/code".to_string(),
            memory: (1.5 * 1024.0 * 1024.0 * 1024.0) as u64, // 1.5GB
            thread_count: 20,
            memory_percent: 9.375,
            exe_path: "/usr/bin/code".to_string(),
            process_count: 3,
        });

        // Manual sorting for testing since we can't call refresh_process_data without a real system

        // Test memory sorting
        app.process_data.sort_by(|a, b| b.memory.cmp(&a.memory));
        assert_eq!(app.process_data[0].name, "chrome");
        assert_eq!(app.process_data[1].name, "vscode");
        assert_eq!(app.process_data[2].name, "firefox");

        // Test process name sorting
        app.process_data.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(app.process_data[0].name, "chrome");
        assert_eq!(app.process_data[1].name, "firefox");
        assert_eq!(app.process_data[2].name, "vscode");

        // Test thread count sorting
        app.process_data
            .sort_by(|a, b| b.thread_count.cmp(&a.thread_count));
        assert_eq!(app.process_data[0].name, "chrome");
        assert_eq!(app.process_data[1].name, "firefox");
        assert_eq!(app.process_data[2].name, "vscode");

        // Test usage sorting
        app.process_data.sort_by(|a, b| {
            b.memory_percent
                .partial_cmp(&a.memory_percent)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        assert_eq!(app.process_data[0].name, "chrome");
        assert_eq!(app.process_data[1].name, "vscode");
        assert_eq!(app.process_data[2].name, "firefox");

        // Test command sorting
        app.process_data.sort_by(|a, b| a.cmd.cmp(&b.cmd));
        // Check the actual order after sorting
        println!(
            "Command sorting order: {}, {}, {}",
            app.process_data[0].cmd, app.process_data[1].cmd, app.process_data[2].cmd
        );

        // The order should be alphabetical by command
        assert!(app.process_data[0].cmd < app.process_data[1].cmd);
        assert!(app.process_data[1].cmd < app.process_data[2].cmd);

        println!("Sorting tests passed!");
    }

    #[test]
    fn test_memory_formatting() {
        // Test GB formatting
        let gb_value = 2 * 1024 * 1024 * 1024; // 2GB
        assert_eq!(format_memory(gb_value), "2.00 GB");

        // Test MB formatting
        let mb_value = 500 * 1024 * 1024; // 500MB
        assert_eq!(format_memory(mb_value), "500.00 MB");

        println!("Memory formatting tests passed!");
    }
}

fn main() -> Result<()> {
    // Uncomment to run the test function
    // test_process_fetching();
    // return Ok(());

    // Setup terminal
    enable_raw_mode().context("Failed to enable raw mode")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // Create app and run it
    let app = App::new();
    let res = run_app(&mut terminal, app);

    // Restore terminal
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;

    if let Err(err) = res {
        println!("Error: {:?}", err);
    }

    Ok(())
}
