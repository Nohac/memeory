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
    widgets::{Block, Borders, Gauge, Row, Table, TableState},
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

struct App {
    system: System,
    table_state: TableState,
    last_update: Instant,
    update_interval: Duration,
    total_memory: u64,
    process_data: Vec<ProcessInfo>,
    last_update_time: String,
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

        // Sort by memory usage (descending)
        process_data.sort_by(|a, b| b.memory.cmp(&a.memory));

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
                    KeyCode::Down => app.next(),
                    KeyCode::Up => app.previous(),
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

    f.render_stateful_widget(table, size, &mut app.table_state);

    // Add detailed gauge for selected process
    if let Some(selected) = app.table_state.selected() {
        if selected < process_data.len() {
            let process = process_data[selected];

            // Create a more detailed title for the gauge
            let title = if process.process_count > 1 {
                format!(
                    "{}: {} ({} processes)",
                    process.name,
                    format_memory(process.memory),
                    process.process_count
                )
            } else {
                format!("{}: {}", process.name, format_memory(process.memory))
            };

            let gauge = Gauge::default()
                .block(Block::default().title(title))
                .gauge_style(Style::default().fg(Color::Green))
                .ratio(process.memory_percent / 100.0)
                .label(format!("{:.1}%", process.memory_percent));

            let gauge_area = Rect::new(size.x + 2, size.y + size.height - 3, size.width - 4, 1);

            f.render_widget(gauge, gauge_area);
        }
    }
}

// Test function to debug process fetching
fn test_process_fetching() {
    let mut system = System::new_all();
    system.refresh_all();

    println!("Total processes: {}", system.processes().len());

    // Print some sample processes
    for (pid, process) in system.processes().iter().take(5) {
        println!(
            "PID: {}, Name: {}, Memory: {} KB",
            pid,
            process.name(),
            process.memory()
        );

        if let Some(parent) = process.parent() {
            if let Some(parent_process) = system.process(parent) {
                println!("  Parent: {} ({})", parent, parent_process.name());
            }
        }

        println!("  Exe: {:?}", process.exe());
        println!("  Cmd: {:?}", process.cmd());
        println!();
    }

    // Test our grouping logic
    let mut parent_map: HashMap<Pid, Pid> = HashMap::new();

    // Find all process parent relationships
    for (pid, process) in system.processes() {
        if let Some(parent_pid) = process.parent() {
            parent_map.insert(*pid, parent_pid);
        }
    }

    // Count processes with parents
    let with_parents = parent_map.len();
    println!("Processes with parents: {}", with_parents);

    // Count unique parents
    let unique_parents = parent_map
        .values()
        .collect::<std::collections::HashSet<_>>()
        .len();
    println!("Unique parent processes: {}", unique_parents);

    // Find processes with PID 1 as parent
    let pid1_children = parent_map
        .iter()
        .filter(|&(_, parent)| *parent == Pid::from_u32(1))
        .count();
    println!("Direct children of PID 1: {}", pid1_children);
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
