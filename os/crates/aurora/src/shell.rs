//! The `Os` object: owns the VFS, scheduler and frame allocator, and
//! interprets shell commands. Both the WebAssembly build and the bare-metal
//! kernel use this exact code.

use crate::mem::{FrameAllocator, FRAME_SIZE};
use crate::sched::Scheduler;
use crate::theme::Theme;
use crate::vfs::{normalize, Vfs};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Scheduler ticks per second.
pub const TICK_HZ: u64 = 100;
/// Output prefix instructing the host to open a URL in the browser.
pub const OPEN_PREFIX: &str = "\u{1b}open:";
/// Output that tells a terminal to clear its screen.
pub const CLEAR: &str = "\u{c}";

/// A browser bookmark. It lives in the shared core so the WASM host, the
/// kernel, and the tests use one model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

pub struct Os {
    pub vfs: Vfs,
    pub sched: Scheduler,
    pub frames: FrameAllocator,
    pub cwd: String,
    pub hostname: String,
    pub history: Vec<String>,
    pub theme: Theme,
    pub bookmarks: Vec<Bookmark>,
    /// Last URL passed to `open`, used by `bookmark` without an argument.
    pub last_url: String,
    kernel_frames: usize,
}

impl Os {
    /// Boot a fresh system with `total_kib` KiB of physical memory.
    pub fn new(total_kib: usize) -> Os {
        let total_frames = (total_kib * 1024 / FRAME_SIZE).max(64);
        let mut frames = FrameAllocator::new(total_frames);
        let mut sched = Scheduler::new(5);
        // The kernel image and boot structures.
        let kernel_frames = 16;
        for _ in 0..kernel_frames {
            frames.alloc();
        }
        for (name, prio, pages) in [
            ("init", 0u8, 2usize),
            ("compositor", 4, 8),
            ("netd", 4, 4),
            ("shell", 4, 4),
            ("browser", 4, 16),
        ] {
            let f: Vec<usize> = (0..pages).filter_map(|_| frames.alloc()).collect();
            let pid = sched.spawn(name, prio, None, f);
            if name == "init" {
                // init sleeps in wait(2) for its children, like on a real system
                sched.block(pid);
            }
        }
        Os {
            vfs: Vfs::new(),
            sched,
            frames,
            cwd: "/home/user".to_string(),
            hostname: "aurora".to_string(),
            history: Vec::new(),
            theme: Theme::default(),
            bookmarks: Vec::new(),
            last_url: "about:home".to_string(),
            kernel_frames,
        }
    }

    /// Advance the system clock by `n` ticks.
    pub fn tick(&mut self, n: u32) {
        for _ in 0..n {
            if let Some(process) = self.sched.tick() {
                for frame in process.frames {
                    let _ = self.frames.free(frame);
                }
            }
        }
    }

    pub fn uptime_secs(&self) -> u64 {
        self.sched.ticks / TICK_HZ
    }

    pub fn prompt(&self) -> String {
        format!("user@{}:{}$ ", self.hostname, self.cwd)
    }

    /// Execute one command line and return its output (may be empty).
    pub fn exec(&mut self, line: &str) -> String {
        let line = line.trim();
        if line.is_empty() {
            return String::new();
        }
        self.history.push(line.to_string());
        let args = match split_args(line) {
            Ok(a) => a,
            Err(e) => return format!("shell: {}\n", e),
        };
        if args.is_empty() {
            return String::new();
        }
        let cmd = args[0].as_str();
        let rest = &args[1..];
        match cmd {
            "help" => HELP.to_string(),
            "echo" => format!("{}\n", rest.join(" ")),
            "clear" => CLEAR.to_string(),
            "pwd" => format!("{}\n", self.cwd),
            "whoami" => "user\n".to_string(),
            "hostname" => format!("{}\n", self.hostname),
            "uname" => {
                if rest.first().map(|s| s.as_str()) == Some("-a") {
                    format!(
                        "Aurora {} {} {} (Rust, no_std)\n",
                        self.hostname,
                        crate::VERSION,
                        "x86_64/wasm32"
                    )
                } else {
                    "Aurora\n".to_string()
                }
            }
            "uptime" => format!(
                "up {}s, {} ticks, {} context switches\n",
                self.uptime_secs(),
                self.sched.ticks,
                self.sched.context_switches
            ),
            "history" => self
                .history
                .iter()
                .enumerate()
                .map(|(i, h)| format!("{:4}  {}\n", i + 1, h))
                .collect(),
            "cd" => {
                let target = normalize(
                    &self.cwd,
                    rest.first().map(|s| s.as_str()).unwrap_or("/home/user"),
                );
                if self.vfs.is_dir(&target) {
                    self.cwd = target;
                    String::new()
                } else {
                    format!("cd: {}: No such directory\n", target)
                }
            }
            "ls" => self.cmd_ls(rest),
            "cat" => {
                if rest.is_empty() {
                    return "cat: missing file operand\n".to_string();
                }
                let mut out = String::new();
                for f in rest {
                    let p = normalize(&self.cwd, f);
                    match self.vfs.read(&p) {
                        Ok(d) => out.push_str(&String::from_utf8_lossy(d)),
                        Err(e) => out.push_str(&format!("cat: {}: {}\n", f, e.message())),
                    }
                }
                out
            }
            "head" => {
                let (n, file) = match rest {
                    [flag, n, f] if flag == "-n" => (n.parse::<usize>().unwrap_or(10), f),
                    [f] => (10, f),
                    _ => return "usage: head [-n N] FILE\n".to_string(),
                };
                match self.vfs.read(&normalize(&self.cwd, file)) {
                    Ok(d) => String::from_utf8_lossy(d)
                        .lines()
                        .take(n)
                        .map(|l| format!("{}\n", l))
                        .collect(),
                    Err(e) => format!("head: {}: {}\n", file, e.message()),
                }
            }
            "wc" => match rest.first() {
                Some(f) => match self.vfs.read(&normalize(&self.cwd, f)) {
                    Ok(d) => {
                        let s = String::from_utf8_lossy(d);
                        format!(
                            "{} {} {} {}\n",
                            s.lines().count(),
                            s.split_whitespace().count(),
                            d.len(),
                            f
                        )
                    }
                    Err(e) => format!("wc: {}: {}\n", f, e.message()),
                },
                None => "usage: wc FILE\n".to_string(),
            },
            "mkdir" => {
                let (parents, names): (bool, Vec<&String>) = match rest.first().map(|s| s.as_str())
                {
                    Some("-p") => (true, rest[1..].iter().collect()),
                    _ => (false, rest.iter().collect()),
                };
                if names.is_empty() {
                    return "mkdir: missing operand\n".to_string();
                }
                let mut out = String::new();
                for n in names {
                    let p = normalize(&self.cwd, n);
                    let r = if parents {
                        self.vfs.mkdir_p(&p)
                    } else {
                        self.vfs.mkdir(&p)
                    };
                    if let Err(e) = r {
                        out.push_str(&format!("mkdir: {}: {}\n", n, e.message()));
                    }
                }
                out
            }
            "touch" => {
                let mut out = String::new();
                for n in rest {
                    let p = normalize(&self.cwd, n);
                    if !self.vfs.exists(&p) {
                        if let Err(e) = self.vfs.write(&p, b"") {
                            out.push_str(&format!("touch: {}: {}\n", n, e.message()));
                        }
                    }
                }
                out
            }
            "rm" => {
                let (rec, names): (bool, Vec<&String>) = match rest.first().map(|s| s.as_str()) {
                    Some("-r") | Some("-rf") => (true, rest[1..].iter().collect()),
                    _ => (false, rest.iter().collect()),
                };
                let mut out = String::new();
                for n in names {
                    if let Err(e) = self.vfs.remove(&normalize(&self.cwd, n), rec) {
                        out.push_str(&format!("rm: {}: {}\n", n, e.message()));
                    }
                }
                out
            }
            "write" | "append" => {
                if rest.len() < 2 {
                    return format!("usage: {} FILE TEXT...\n", cmd);
                }
                let p = normalize(&self.cwd, &rest[0]);
                let mut data = rest[1..].join(" ").into_bytes();
                data.push(b'\n');
                let r = if cmd == "write" {
                    self.vfs.write(&p, &data)
                } else {
                    self.vfs.append(&p, &data)
                };
                match r {
                    Ok(()) => String::new(),
                    Err(e) => format!("{}: {}: {}\n", cmd, rest[0], e.message()),
                }
            }
            "cp" | "mv" => {
                if rest.len() != 2 {
                    return format!("usage: {} SRC DST\n", cmd);
                }
                let (a, b) = (
                    normalize(&self.cwd, &rest[0]),
                    normalize(&self.cwd, &rest[1]),
                );
                let b = if self.vfs.is_dir(&b) {
                    format!(
                        "{}/{}",
                        b.trim_end_matches('/'),
                        a.rsplit('/').next().unwrap_or("")
                    )
                } else {
                    b
                };
                let r = if cmd == "cp" {
                    self.vfs.copy_file(&a, &b)
                } else {
                    self.vfs.rename(&a, &b)
                };
                match r {
                    Ok(()) => String::new(),
                    Err(e) => format!("{}: {}\n", cmd, e.message()),
                }
            }
            "ps" => self.cmd_ps(),
            "spawn" => self.cmd_spawn(rest),
            "kill" => match rest.first().and_then(|s| s.parse::<u32>().ok()) {
                Some(pid) => {
                    if pid == 1 {
                        return "kill: refusing to kill init\n".to_string();
                    }
                    match self.sched.kill(pid) {
                        Some(p) => {
                            for f in p.frames {
                                let _ = self.frames.free(f);
                            }
                            format!("killed {} ({})\n", pid, p.name)
                        }
                        None => format!("kill: ({}) - No such process\n", pid),
                    }
                }
                None => "usage: kill PID\n".to_string(),
            },
            "free" => {
                let k = FRAME_SIZE / 1024;
                format!(
                    "              total        used        free\nMem(KiB): {:>9}   {:>9}   {:>9}\nFrames:   {:>9}   {:>9}   {:>9}  (4 KiB each, kernel: {})\n",
                    self.frames.total() * k,
                    self.frames.used_frames() * k,
                    self.frames.free_frames() * k,
                    self.frames.total(),
                    self.frames.used_frames(),
                    self.frames.free_frames(),
                    self.kernel_frames
                )
            }
            "df" => format!(
                "vfs: {} entries, {} bytes in files\n",
                self.vfs.count(),
                self.vfs.total_bytes()
            ),
            "calc" => match calc(&rest.join(" ")) {
                Ok(v) => format!("{}\n", v),
                Err(e) => format!("calc: {}\n", e),
            },
            "open" | "browse" => match rest.first() {
                Some(u) => {
                    self.last_url = u.clone();
                    format!("{}{}\n", OPEN_PREFIX, u)
                }
                None => "usage: open URL\n".to_string(),
            },
            "theme" => {
                if rest.is_empty() {
                    return self.theme.describe() + "\n";
                }
                let mut out = String::new();
                for word in rest {
                    if !self.theme.set(&word.to_ascii_lowercase()) {
                        out.push_str(&format!("theme: unknown setting: {}\n", word));
                    }
                }
                out.push_str(&self.theme.describe());
                out.push('\n');
                out
            }
            "bookmark" => {
                let url = rest
                    .first()
                    .cloned()
                    .unwrap_or_else(|| self.last_url.clone());
                let title = if rest.len() > 1 {
                    rest[1..].join(" ")
                } else {
                    url.clone()
                };
                if self.bookmarks.iter().any(|b| b.url == url) {
                    format!("bookmark: already saved: {}\n", url)
                } else {
                    self.bookmarks.push(Bookmark {
                        title,
                        url: url.clone(),
                    });
                    format!("bookmark: saved {}\n", url)
                }
            }
            "bookmarks" => {
                if self.bookmarks.is_empty() {
                    "no bookmarks (try `bookmark about:home`)\n".to_string()
                } else {
                    let mut out = String::new();
                    for (index, bookmark) in self.bookmarks.iter().enumerate() {
                        out.push_str(&format!(
                            "{:>2}  {}  {}\n",
                            index + 1,
                            bookmark.url,
                            bookmark.title
                        ));
                    }
                    out
                }
            }
            "tree" => {
                let path = rest.first().map(|s| s.as_str()).unwrap_or(".");
                let target = normalize(&self.cwd, path);
                if !self.vfs.is_dir(&target) {
                    return format!("tree: {}: Not a directory\n", path);
                }
                let mut out = format!("{}\n", target);
                self.tree_into(&mut out, &target, "", 0);
                out
            }
            "stat" => match rest.first() {
                Some(name) => {
                    let path = normalize(&self.cwd, name);
                    if self.vfs.is_dir(&path) {
                        let children = self.vfs.list(&path).map(|l| l.len()).unwrap_or(0);
                        format!("Path: {}\nType: directory\nChildren: {}\n", path, children)
                    } else {
                        match self.vfs.read(&path) {
                            Ok(data) => format!(
                                "Path: {}\nType: file\nSize: {} bytes\nLines: {}\n",
                                path,
                                data.len(),
                                String::from_utf8_lossy(data).lines().count()
                            ),
                            Err(e) => format!("stat: {}: {}\n", name, e.message()),
                        }
                    }
                }
                None => "usage: stat PATH\n".to_string(),
            },
            "storage" => format!(
                "vfs: {} entries, {} bytes in files, {} frames free ({} KiB)\n",
                self.vfs.count(),
                self.vfs.total_bytes(),
                self.frames.free_frames(),
                self.frames.free_frames() * (FRAME_SIZE / 1024)
            ),
            other => format!("{}: command not found (try `help`)\n", other),
        }
    }

    /// Append a depth-bounded tree below `path`.
    fn tree_into(&self, out: &mut String, path: &str, prefix: &str, depth: usize) {
        if depth > 5 {
            out.push_str(prefix);
            out.push_str("...\n");
            return;
        }
        let entries = match self.vfs.list(path) {
            Ok(entries) => entries,
            Err(_) => return,
        };
        for (index, entry) in entries.iter().enumerate() {
            let last = index + 1 == entries.len();
            out.push_str(prefix);
            out.push_str(if last { "`-- " } else { "|-- " });
            out.push_str(&entry.name);
            if entry.is_dir {
                out.push('/');
            }
            out.push('\n');
            if entry.is_dir {
                let child = alloc::format!("{}/{}", path.trim_end_matches('/'), entry.name);
                let next = alloc::format!("{}{}", prefix, if last { "    " } else { "|   " });
                self.tree_into(out, &child, &next, depth + 1);
            }
        }
    }

    /// Complete the last token from the shell command list or the VFS.
    /// Returns `None` when nothing matches or several candidates match.
    pub fn complete(&self, input: &str) -> Option<String> {
        if !input.contains(' ') {
            let prefix = input;
            let mut matches = COMMANDS.iter().filter(|c| c.starts_with(prefix));
            let first = *matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            return Some((*first).to_string());
        }
        let split = input.rfind(' ')?;
        let (head, tail) = (&input[..=split], &input[split + 1..]);
        let (dir_part, base) = match tail.rfind('/') {
            Some(index) => (&tail[..=index], &tail[index + 1..]),
            None => ("", tail),
        };
        let dir_path = normalize(&self.cwd, if dir_part.is_empty() { "." } else { dir_part });
        let entries = self.vfs.list(&dir_path).ok()?;
        let mut hit: Option<(String, bool)> = None;
        for entry in entries {
            if entry.name.starts_with(base) && entry.name != base {
                if hit.is_some() {
                    return None;
                }
                hit = Some((entry.name, entry.is_dir));
            }
        }
        let (name, is_dir) = hit?;
        Some(alloc::format!(
            "{}{}{}{}",
            head,
            dir_part,
            name,
            if is_dir { "/" } else { "" }
        ))
    }

    fn cmd_ls(&self, rest: &[String]) -> String {
        let long = rest.iter().any(|a| a == "-l" || a == "-la");
        let path = rest
            .iter()
            .find(|a| !a.starts_with('-'))
            .map(|s| s.as_str())
            .unwrap_or(".");
        let p = normalize(&self.cwd, path);
        match self.vfs.list(&p) {
            Ok(entries) => {
                let mut out = String::new();
                for e in entries {
                    if long {
                        out.push_str(&format!(
                            "{} {:>8} {}\n",
                            if e.is_dir { "d" } else { "-" },
                            e.size,
                            e.name
                        ));
                    } else {
                        out.push_str(&e.name);
                        out.push_str(if e.is_dir { "/  " } else { "  " });
                    }
                }
                if !long && !out.is_empty() {
                    out.push('\n');
                }
                out
            }
            Err(_) => match self.vfs.read(&p) {
                Ok(d) => format!("{} {:>8} {}\n", "-", d.len(), path),
                Err(e) => format!("ls: {}: {}\n", path, e.message()),
            },
        }
    }

    fn cmd_ps(&self) -> String {
        let mut out = String::from("  PID PRI STATE    TICKS  KIB  NAME\n");
        for p in &self.sched.procs {
            out.push_str(&format!(
                "{:>5} {:>3} {:<6} {:>7} {:>4}  {}\n",
                p.pid,
                p.priority,
                p.state.as_str(),
                p.cpu_ticks,
                p.frames.len() * (FRAME_SIZE / 1024),
                p.name
            ));
        }
        out
    }

    fn cmd_spawn(&mut self, rest: &[String]) -> String {
        let name = match rest.first() {
            Some(n) => n.clone(),
            None => return "usage: spawn NAME [PRIORITY 0-7] [BURST_TICKS]\n".to_string(),
        };
        let prio = rest
            .get(1)
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(4)
            .min(7);
        let burst = rest.get(2).and_then(|s| s.parse::<u64>().ok());
        let pages = 4;
        if self.frames.free_frames() < pages {
            return "spawn: out of memory\n".to_string();
        }
        let f: Vec<usize> = (0..pages).filter_map(|_| self.frames.alloc()).collect();
        let pid = self.sched.spawn(&name, prio, burst, f);
        format!("spawned {} with pid {} (priority {})\n", name, pid, prio)
    }
}

/// Command names used by Tab completion. Keep this list in sync with `exec`.
pub const COMMANDS: [&str; 35] = [
    "help",
    "echo",
    "clear",
    "pwd",
    "whoami",
    "hostname",
    "uname",
    "uptime",
    "history",
    "cd",
    "ls",
    "cat",
    "head",
    "wc",
    "mkdir",
    "touch",
    "rm",
    "write",
    "append",
    "cp",
    "mv",
    "ps",
    "spawn",
    "kill",
    "free",
    "df",
    "storage",
    "calc",
    "open",
    "browse",
    "bookmark",
    "bookmarks",
    "theme",
    "tree",
    "stat",
];

const HELP: &str = "Aurora shell - built-in commands:
  help                     this text
  ls [-l] [PATH]           list directory      cd [PATH] / pwd
  cat FILE...              print files         head [-n N] FILE / wc FILE
  mkdir [-p] DIR...        make directories    touch FILE... / rm [-r] PATH...
  write FILE TEXT...       overwrite file      append FILE TEXT...
  cp SRC DST / mv SRC DST  copy / move
  tree [PATH] / stat PATH  directory tree / one entry
  ps                       process table       spawn NAME [PRIO] [TICKS]
  kill PID                 terminate process   free  (physical frames)
  uname [-a] / uptime / hostname / whoami / history / df / storage
  calc EXPR                integer calculator, e.g. calc (2+3)*4
  open URL / bookmark [URL] / bookmarks
  theme [lime|cyan|amber|violet|field|grid|noir|motion|still]
  clear                    clear the screen
  window keys: F1-F6 open  Alt+Tab cycle  Ctrl+K launcher  Ctrl+T theme
               Ctrl+M minimize  Ctrl+W close  Ctrl+Space maximize  Alt+arrows move
";

/// Split a command line into arguments, honouring single and double quotes.
pub fn split_args(line: &str) -> Result<Vec<String>, &'static str> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_arg = false;
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    in_arg = true;
                }
                c if c.is_whitespace() => {
                    if in_arg {
                        out.push(core::mem::take(&mut cur));
                        in_arg = false;
                    }
                }
                c => {
                    cur.push(c);
                    in_arg = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err("unterminated quote");
    }
    if in_arg {
        out.push(cur);
    }
    Ok(out)
}

/// Integer expression evaluator: `+ - * / %`, unary minus and parentheses.
pub fn calc(expr: &str) -> Result<i64, &'static str> {
    struct P<'a> {
        s: &'a [u8],
        i: usize,
    }
    impl<'a> P<'a> {
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i] == b' ' {
                self.i += 1;
            }
        }
        fn expr(&mut self) -> Result<i64, &'static str> {
            let mut v = self.term()?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'+') => {
                        self.i += 1;
                        v = v.checked_add(self.term()?).ok_or("overflow")?;
                    }
                    Some(b'-') => {
                        self.i += 1;
                        v = v.checked_sub(self.term()?).ok_or("overflow")?;
                    }
                    _ => return Ok(v),
                }
            }
        }
        fn term(&mut self) -> Result<i64, &'static str> {
            let mut v = self.factor()?;
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b'*') => {
                        self.i += 1;
                        v = v.checked_mul(self.factor()?).ok_or("overflow")?;
                    }
                    Some(b'/') => {
                        self.i += 1;
                        let d = self.factor()?;
                        v = v.checked_div(d).ok_or("division by zero")?;
                    }
                    Some(b'%') => {
                        self.i += 1;
                        let d = self.factor()?;
                        v = v.checked_rem(d).ok_or("division by zero")?;
                    }
                    _ => return Ok(v),
                }
            }
        }
        fn factor(&mut self) -> Result<i64, &'static str> {
            self.ws();
            match self.s.get(self.i) {
                Some(b'-') => {
                    self.i += 1;
                    Ok(-self.factor()?)
                }
                Some(b'(') => {
                    self.i += 1;
                    let v = self.expr()?;
                    self.ws();
                    if self.s.get(self.i) == Some(&b')') {
                        self.i += 1;
                        Ok(v)
                    } else {
                        Err("expected ')'")
                    }
                }
                Some(c) if c.is_ascii_digit() => {
                    let mut v: i64 = 0;
                    while let Some(d) = self.s.get(self.i).filter(|d| d.is_ascii_digit()) {
                        v = v
                            .checked_mul(10)
                            .and_then(|x| x.checked_add((d - b'0') as i64))
                            .ok_or("overflow")?;
                        self.i += 1;
                    }
                    Ok(v)
                }
                _ => Err("syntax error"),
            }
        }
    }
    let mut p = P {
        s: expr.as_bytes(),
        i: 0,
    };
    let v = p.expr()?;
    p.ws();
    if p.i != p.s.len() {
        return Err("syntax error");
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(
            split_args("echo 'a b' \"c d\" e").unwrap(),
            ["echo", "a b", "c d", "e"]
        );
        assert_eq!(split_args("a \"\" b").unwrap(), ["a", "", "b"]);
        assert!(split_args("echo 'oops").is_err());
    }

    #[test]
    fn calculator() {
        assert_eq!(calc("1+2*3"), Ok(7));
        assert_eq!(calc("(1+2)*3"), Ok(9));
        assert_eq!(calc("-4 + 10 % 3"), Ok(-3));
        assert_eq!(calc("1/0"), Err("division by zero"));
        assert_eq!(calc("2 +"), Err("syntax error"));
        assert_eq!(calc("9223372036854775807+1"), Err("overflow"));
    }

    #[test]
    fn filesystem_commands() {
        let mut os = Os::new(8192);
        assert_eq!(os.exec("pwd"), "/home/user\n");
        assert_eq!(os.exec("mkdir -p /tmp/a/b"), "");
        assert_eq!(os.exec("cd /tmp/a"), "");
        assert_eq!(os.exec("write f.txt hello world"), "");
        assert_eq!(os.exec("cat f.txt"), "hello world\n");
        assert_eq!(os.exec("cp f.txt b/g.txt"), "");
        assert_eq!(os.exec("ls b"), "g.txt  \n");
        assert_eq!(os.exec("mv f.txt h.txt"), "");
        assert!(os.exec("cat f.txt").contains("No such file"));
        assert!(
            os.exec("rm b").contains("Is a directory") || os.exec("rm b").contains("Directory")
        );
        assert_eq!(os.exec("rm -r b"), "");
        assert!(os.exec("cd /nope").contains("No such directory"));
        assert_eq!(os.exec("wc /etc/hostname"), "1 1 7 /etc/hostname\n");
    }

    #[test]
    fn process_commands_and_memory_accounting() {
        let mut os = Os::new(8192);
        let free0 = os.frames.free_frames();
        let out = os.exec("spawn worker 3 20");
        assert!(out.contains("pid 6"));
        assert_eq!(os.frames.free_frames(), free0 - 4);
        assert!(os.exec("ps").contains("worker"));
        os.tick(500);
        // worker finished its burst and returned its frames
        assert!(!os.exec("ps").contains("worker"));
        assert_eq!(os.frames.free_frames(), free0);
        os.exec("spawn victim 7");
        assert!(os.exec("kill 7").contains("killed 7"));
        assert_eq!(os.frames.free_frames(), free0);
        assert!(os.exec("kill 1").contains("refusing"));
        assert!(os.exec("kill 99").contains("No such process"));
    }

    #[test]
    fn theme_and_bookmark_commands_are_stateful() {
        let mut os = Os::new(8192);
        assert!(os.exec("theme").contains("accent=lime"));
        assert!(os
            .exec("theme cyan grid still")
            .contains("accent=cyan wallpaper=grid motion=off"));
        assert!(os.exec("theme rainbow").contains("unknown setting"));
        os.exec("open about:home");
        assert!(os.exec("bookmark").contains("saved about:home"));
        assert!(os.exec("bookmark about:home").contains("already saved"));
        assert!(os
            .exec("bookmark about:features Docs")
            .contains("saved about:features"));
        let list = os.exec("bookmarks");
        assert!(list.contains("about:home") && list.contains("about:features"));
        assert_eq!(os.bookmarks.len(), 2);
        assert_eq!(os.bookmarks[1].title, "Docs");
    }

    #[test]
    fn tree_stat_and_storage_read_real_entries() {
        let mut os = Os::new(8192);
        let tree = os.exec("tree /etc");
        assert!(tree.starts_with("/etc\n"), "{tree}");
        assert!(
            tree.contains("|-- os-release") || tree.contains("`-- os-release"),
            "{tree}"
        );
        let stat = os.exec("stat /etc/hostname");
        assert!(stat.contains("Type: file"));
        assert!(stat.contains("Size: 7 bytes"));
        assert!(os.exec("stat /etc").contains("Type: directory"));
        assert!(os.exec("stat /nope").contains("No such file"));
        assert!(os.exec("tree /nope").contains("Not a directory"));
        let storage = os.exec("storage");
        assert!(storage.contains("vfs:") && storage.contains("frames free"));
    }

    #[test]
    fn completion_matches_commands_and_paths() {
        let mut os = Os::new(8192);
        assert_eq!(os.complete("cal").as_deref(), Some("calc"));
        assert_eq!(os.complete("b"), None);
        assert_eq!(os.complete("cat wel").as_deref(), Some("cat welcome.txt"));
        assert_eq!(os.complete("ls /et").as_deref(), Some("ls /etc/"));
        assert_eq!(
            os.complete("cat /etc/host").as_deref(),
            Some("cat /etc/hostname")
        );
        assert_eq!(os.complete("cat /etc/"), None);
        assert_eq!(os.complete(""), None);
        os.exec("write /tmp/only-one value");
        assert_eq!(
            os.complete("cat /tmp/only").as_deref(),
            Some("cat /tmp/only-one")
        );
    }

    #[test]
    fn misc_commands() {
        let mut os = Os::new(8192);
        assert_eq!(os.exec("calc 6*7"), "42\n");
        assert!(os.exec("bogus").contains("command not found"));
        assert_eq!(os.exec("open about:home"), "\u{1b}open:about:home\n");
        assert_eq!(os.exec("clear"), CLEAR);
        assert!(os.exec("help").contains("spawn"));
        assert!(os.exec("uname -a").contains("Aurora"));
        assert_eq!(os.exec(""), "");
    }
}
