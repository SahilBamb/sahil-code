use crossterm::style::Stylize;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, CodeBlockKind};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use syntect::util::as_24_bit_terminal_escaped;
use std::io::{self, Write};

pub struct MarkdownRenderer {
    ss: SyntaxSet,
    ts: ThemeSet,
    theme_name: String,
}

impl MarkdownRenderer {
    pub fn new() -> Self {
        Self {
            ss: SyntaxSet::load_defaults_newlines(),
            ts: ThemeSet::load_defaults(),
            theme_name: "base16-ocean.dark".to_string(),
        }
    }

    pub fn render_to_stderr(&self, text: &str) -> io::Result<()> {
        let mut out = io::stderr();
        let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
        let parser = Parser::new_ext(text, options);

        let mut in_code_block = false;
        let mut code_lang = String::new();
        let mut code_buffer = String::new();
        let mut in_heading = false;
        let mut in_bold = false;
        let mut in_italic = false;
        let mut in_list = false;

        for event in parser {
            match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    in_heading = true;
                    let prefix = match level {
                        pulldown_cmark::HeadingLevel::H1 => "\n# ",
                        pulldown_cmark::HeadingLevel::H2 => "\n## ",
                        pulldown_cmark::HeadingLevel::H3 => "\n### ",
                        _ => "\n#### ",
                    };
                    write!(out, "{}", prefix.bold().cyan())?;
                }
                Event::End(TagEnd::Heading(_)) => {
                    in_heading = false;
                    writeln!(out)?;
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    in_code_block = true;
                    code_buffer.clear();
                    code_lang = match kind {
                        CodeBlockKind::Fenced(lang) => lang.to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                }
                Event::End(TagEnd::CodeBlock) => {
                    in_code_block = false;
                    self.render_code_block(&mut out, &code_lang, &code_buffer)?;
                    code_buffer.clear();
                }
                Event::Start(Tag::Strong) => in_bold = true,
                Event::End(TagEnd::Strong) => in_bold = false,
                Event::Start(Tag::Emphasis) => in_italic = true,
                Event::End(TagEnd::Emphasis) => in_italic = false,
                Event::Start(Tag::List(_)) => in_list = true,
                Event::End(TagEnd::List(_)) => {
                    in_list = false;
                    writeln!(out)?;
                }
                Event::Start(Tag::Item) => {
                    write!(out, "  {} ", "•".dark_grey())?;
                }
                Event::End(TagEnd::Item) => {
                    writeln!(out)?;
                }
                Event::Start(Tag::Paragraph) => {}
                Event::End(TagEnd::Paragraph) => {
                    if !in_list {
                        writeln!(out)?;
                    }
                }
                Event::Text(text) => {
                    if in_code_block {
                        code_buffer.push_str(&text);
                    } else if in_heading {
                        write!(out, "{}", text.as_ref().bold().cyan())?;
                    } else if in_bold {
                        write!(out, "{}", text.as_ref().bold())?;
                    } else if in_italic {
                        write!(out, "{}", text.as_ref().italic())?;
                    } else {
                        write!(out, "{text}")?;
                    }
                }
                Event::Code(code) => {
                    write!(out, "{}", format!("`{code}`").dark_yellow())?;
                }
                Event::SoftBreak | Event::HardBreak => {
                    writeln!(out)?;
                }
                Event::Rule => {
                    writeln!(out, "{}", "─".repeat(40).dark_grey())?;
                }
                _ => {}
            }
        }

        out.flush()
    }

    fn render_code_block(&self, out: &mut impl Write, lang: &str, code: &str) -> io::Result<()> {
        let syntax = if lang.is_empty() {
            self.ss.find_syntax_plain_text()
        } else {
            self.ss
                .find_syntax_by_token(lang)
                .unwrap_or_else(|| self.ss.find_syntax_plain_text())
        };

        let theme = &self.ts.themes[&self.theme_name];

        writeln!(out, "{}", "┌─".dark_grey())?;

        let mut highlighter = HighlightLines::new(syntax, theme);
        for line in code.lines() {
            if let Ok(ranges) = highlighter.highlight_line(line, &self.ss) {
                let escaped = as_24_bit_terminal_escaped(&ranges, false);
                writeln!(out, "{} {escaped}\x1b[0m", "│".dark_grey())?;
            } else {
                writeln!(out, "{} {line}", "│".dark_grey())?;
            }
        }

        writeln!(out, "{}", "└─".dark_grey())
    }
}

impl Default for MarkdownRenderer {
    fn default() -> Self {
        Self::new()
    }
}
