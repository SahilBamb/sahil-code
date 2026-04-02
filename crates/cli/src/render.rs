use crossterm::style::{self, Stylize};
use std::io::{self, Write};
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct ColorTheme {
    pub spinner: style::Color,
    pub success: style::Color,
    pub error: style::Color,
    pub tool_name: style::Color,
    pub dim: style::Color,
    pub panel_border: style::Color,
}

impl Default for ColorTheme {
    fn default() -> Self {
        Self {
            spinner: style::Color::Cyan,
            success: style::Color::Green,
            error: style::Color::Red,
            tool_name: style::Color::Yellow,
            dim: style::Color::DarkGrey,
            panel_border: style::Color::DarkGrey,
        }
    }
}

pub struct Spinner {
    active: bool,
    start: Instant,
    tool_context: Option<String>,
}

impl Spinner {
    pub fn new() -> Self {
        Self {
            active: false,
            start: Instant::now(),
            tool_context: None,
        }
    }

    pub fn tick(&mut self, message: &str, theme: ColorTheme) -> io::Result<()> {
        self.active = true;
        self.start = Instant::now();
        let mut out = io::stderr();
        write!(
            out,
            "\r{} {}",
            "⠋".with(theme.spinner),
            message.with(theme.dim)
        )?;
        out.flush()
    }

    #[allow(dead_code)]
    pub fn tick_tool(&mut self, tool_name: &str, theme: ColorTheme) -> io::Result<()> {
        self.active = true;
        self.start = Instant::now();
        self.tool_context = Some(tool_name.to_string());

        let message = match tool_name {
            "bash" => "Running command...",
            "read_file" => "Reading file...",
            "write_file" => "Writing file...",
            "edit_file" => "Editing file...",
            "glob_search" => "Searching files...",
            "grep_search" => "Searching content...",
            "list_directory" => "Listing directory...",
            "web_fetch" => "Fetching URL...",
            "diff_files" => "Comparing files...",
            _ => "Executing tool...",
        };

        let mut out = io::stderr();
        write!(
            out,
            "\r{} {} {}",
            "⠋".with(theme.spinner),
            tool_name.with(theme.tool_name),
            message.with(theme.dim)
        )?;
        out.flush()
    }

    pub fn finish(&mut self, message: &str, theme: ColorTheme) -> io::Result<()> {
        let elapsed = self.start.elapsed().as_millis();
        self.active = false;
        self.tool_context = None;
        let mut out = io::stderr();
        if elapsed > 100 {
            write!(
                out,
                "\r{} {} {}\n",
                "✓".with(theme.success),
                message,
                format!("({elapsed}ms)").with(theme.dim)
            )?;
        } else {
            write!(out, "\r{} {}\n", "✓".with(theme.success), message)?;
        }
        out.flush()
    }

    pub fn fail(&mut self, message: &str, theme: ColorTheme) -> io::Result<()> {
        self.active = false;
        self.tool_context = None;
        let mut out = io::stderr();
        write!(out, "\r{} {}\n", "✗".with(theme.error), message)?;
        out.flush()
    }
}

pub fn print_tool_header(tool_name: &str, theme: ColorTheme) {
    eprintln!(
        "\n{} {}",
        "→".with(theme.tool_name),
        tool_name.with(theme.tool_name).bold()
    );
}

pub fn print_tool_result(output: &str, is_error: bool, theme: ColorTheme) {
    if is_error {
        print_panel(output, theme.error, theme);
    } else {
        let preview: String = output.chars().take(800).collect();
        let truncated = preview.len() < output.len();
        let display = if truncated {
            format!("{preview}...")
        } else {
            preview
        };
        print_panel(&display, theme.panel_border, theme);
    }
}

fn print_panel(content: &str, border_color: style::Color, _theme: ColorTheme) {
    let border = "│".with(border_color);
    for line in content.lines() {
        eprintln!("  {border} {line}");
    }
}
