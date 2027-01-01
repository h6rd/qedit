use super::{ext, name, App};
use eframe::egui;
use std::{io::Write, path::{Path, PathBuf}, process::{Command, Stdio}, sync::mpsc, thread};

pub struct Done {
    path: PathBuf,
    before: String,
    result: Result<String, String>,
}

pub type Job = mpsc::Receiver<Done>;

pub fn supported(kind: &str) -> bool {
    matches!(kind, "js" | "mjs" | "ts" | "json" | "css" | "html" | "htm" | "py")
}

fn run(tool: &str, args: &[String], dir: Option<&Path>, input: String) -> Result<String, String> {
    let mut command = Command::new(tool);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(dir) = dir { command.current_dir(dir); }
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{tool} is not installed: sudo pacman -S {tool}"),
        _ => e.to_string(),
    })?;
    let stdin = child.stdin.take();
    let writer = thread::spawn(move || {
        if let Some(mut pipe) = stdin { let _ = pipe.write_all(input.as_bytes()); }
    });
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = writer.join();
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).into_owned()); }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn lines(text: &str, a: usize, b: usize) -> (usize, usize) {
    let byte = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    let (a, mut b) = (byte(a), byte(b));
    if b > a && text[..b].ends_with('\n') { b -= 1; }
    let start = text[..a].rfind('\n').map_or(0, |i| i + 1);
    let end = text[b..].find('\n').map_or(text.len(), |i| b + i);
    (start, end)
}

fn indent(line: &str) -> usize { line.len() - line.trim_start_matches([' ', '\t']).len() }

fn snippet(tool: &str, args: &[String], dir: Option<&Path>, text: &str, start: usize, end: usize) -> Result<String, String> {
    let part = &text[start..end];
    let common = part.lines().filter(|l| !l.trim().is_empty()).map(indent).min().unwrap_or(0);
    let prefix: String = part.lines().find(|l| !l.trim().is_empty()).map_or(String::new(), |l| l.chars().take(common).collect());
    let plain: Vec<&str> = part.lines().map(|l| l.get(common..).unwrap_or("")).collect();
    let formatted = run(tool, args, dir, plain.join("\n"))?;
    let shifted: Vec<String> = formatted.trim_end().lines()
        .map(|l| if l.is_empty() { String::new() } else { format!("{prefix}{l}") })
        .collect();
    Ok(format!("{}{}{}", &text[..start], shifted.join("\n"), &text[end..]))
}

fn format(path: &Path, text: &str, range: Option<(usize, usize)>) -> Result<String, String> {
    let kind = ext(path);
    let file = path.display().to_string();
    let dir = path.parent();
    let range = range.map(|(a, b)| lines(text, a, b));
    if kind == "py" {
        let mut args = vec!["format".to_string(), format!("--stdin-filename={file}")];
        if let Some((start, end)) = range {
            let first = text[..start].matches('\n').count() + 1;
            let last = text[..end].matches('\n').count() + 1;
            args.push(format!("--range={first}:1-{}:1", last + 1));
        }
        args.push("-".into());
        return run("ruff", &args, dir, text.to_string());
    }
    let mut args = vec!["--stdin-filepath".to_string(), file];
    match range {
        Some((start, end)) if matches!(kind.as_str(), "css" | "html" | "htm") => snippet("prettier", &args, dir, text, start, end),
        Some((start, end)) => {
            let units = |n: usize| text[..n].encode_utf16().count();
            args.push(format!("--range-start={}", units(start)));
            args.push(format!("--range-end={}", units(end)));
            run("prettier", &args, dir, text.to_string())
        }
        None => run("prettier", &args, dir, text.to_string()),
    }
}

impl App {
    pub(super) fn start_format(&mut self, ctx: &egui::Context, selection_only: bool) {
        if self.formatting.is_some() { return; }
        let Some(t) = self.tabs.get(self.active).filter(|t| t.diff.is_none()) else { return };
        if !supported(&ext(&t.path)) {
            self.status = "No formatter for this file type".into();
            return;
        }
        let range = if selection_only { self.selection } else { None };
        if selection_only && range.is_none() { return; }
        let (path, before, ctx) = (t.path.clone(), t.text.clone(), ctx.clone());
        let (tx, rx) = mpsc::channel();
        self.formatting = Some(rx);
        self.status = "Formatting...".into();
        thread::spawn(move || {
            let result = format(&path, &before, range);
            let _ = tx.send(Done { path, before, result });
            ctx.request_repaint();
        });
    }

    pub(super) fn finish_format(&mut self) {
        let Some(done) = self.formatting.as_ref().and_then(|r| r.try_recv().ok()) else { return };
        self.formatting = None;
        match done.result {
            Ok(text) => {
                let Some(t) = self.tabs.iter_mut().find(|t| t.path == done.path && t.diff.is_none()) else { return };
                if t.text != done.before {
                    self.status = "File changed while formatting, run it again".into();
                    return;
                }
                if t.text != text {
                    t.text = text;
                    t.dirty = true;
                    self.quit_armed = false;
                    self.close_armed = None;
                    self.selection = None;
                }
                self.status = format!("Formatted {}", name(&done.path));
                self.bump();
            }
            Err(e) => {
                self.status = format!("Format failed: {}", e.lines().next().unwrap_or("unknown error"));
                self.log = e;
                self.panel = true;
            }
        }
    }
}
