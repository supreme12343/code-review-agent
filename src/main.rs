//! Heuristic code-review agent: std-only, offline, deterministic.
//! Reviews a source file (path arg) or a built-in sample diff. Secret-like
//! values are always redacted in the report.

use std::env;
use std::fs;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Severity { Info, Low, Medium, High, Critical }
impl Severity {
    fn label(self) -> &'static str {
        match self { Severity::Info => "INFO", Severity::Low => "LOW",
                     Severity::Medium => "MEDIUM", Severity::High => "HIGH",
                     Severity::Critical => "CRITICAL" }
    }
}

#[derive(Debug)]
struct Finding { severity: Severity, line: usize, rule: &'static str, message: String }

fn redact(line: &str) -> String {
    // Show at most the first 4 chars of any quoted/assigned value.
    if let Some((head, tail)) = line.split_once('=') {
        let shown: String = tail.trim().chars().take(4).collect();
        format!("{}= {shown}***[redacted]", head.trim())
    } else { "***[redacted]".to_string() }
}

fn looks_like_secret(lower: &str) -> bool {
    let keys = ["api_key", "apikey", "secret", "password", "passwd", "token", "private_key"];
    keys.iter().any(|k| lower.contains(k))
        && lower.contains('=')
        && !lower.contains("env") && !lower.contains("getenv")
        && !lower.contains("example") && !lower.contains("placeholder")
        && lower.split('=').nth(1).map(|v| v.trim().trim_matches(['"', '\'', ';']).len() >= 8)
            .unwrap_or(false)
}

fn indent_of(line: &str) -> usize { line.len() - line.trim_start().len() }

/// Track function spans by brace depth from a `fn name(` line (Rust-ish) or
/// `def name(` (Python-ish, by indentation). Returns (name, start, length).
fn long_functions(lines: &[&str], limit: usize) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_start();
        let is_fn = t.starts_with("fn ") || t.starts_with("pub fn ")
            || t.starts_with("async fn ") || t.starts_with("def ");
        if !is_fn { i += 1; continue; }
        let name: String = t.split_whitespace().nth(1).unwrap_or("?")
            .trim_end_matches(|c| c == '(' || c == ':').to_string();
        let base_indent = indent_of(lines[i]);
        let mut depth = 0i32;
        let mut seen_open = false;
        let mut j = i;
        while j < lines.len() {
            depth += lines[j].matches('{').count() as i32;
            depth -= lines[j].matches('}').count() as i32;
            if lines[j].contains('{') { seen_open = true; }
            if seen_open && depth <= 0 { break; }
            if !seen_open && j > i && !lines[j].trim().is_empty()
                && indent_of(lines[j]) <= base_indent { break; }
            j += 1;
        }
        let len = j.saturating_sub(i) + 1;
        if len > limit {
            out.push(Finding { severity: Severity::Medium, line: i + 1,
                rule: "long-function",
                message: format!("function `{name}` spans ~{len} lines (limit {limit}); consider splitting") });
        }
        i = j.max(i + 1);
    }
    out
}

fn review(source: &str) -> Vec<Finding> {
    let lines: Vec<&str> = source.lines().collect();
    let mut findings = Vec::new();
    let mut has_tests = false;
    let mut fn_count = 0usize;

    for (idx, line) in lines.iter().enumerate() {
        let n = idx + 1;
        let lower = line.to_lowercase();
        let t = line.trim();
        if t.starts_with("fn ") || t.contains(" fn ") || t.starts_with("def ") { fn_count += 1; }
        if lower.contains("#[test]") || lower.contains("def test_")
            || lower.contains("mod tests") { has_tests = true; }

        if looks_like_secret(&lower) {
            findings.push(Finding { severity: Severity::Critical, line: n,
                rule: "hardcoded-secret",
                message: format!("possible hardcoded secret: {}", redact(line)) });
        }
        if lower.contains("todo") || lower.contains("fixme") || lower.contains("xxx") {
            findings.push(Finding { severity: Severity::Low, line: n, rule: "todo",
                message: format!("unresolved marker: {}", t.chars().take(80).collect::<String>()) });
        }
        if line.contains(".unwrap()") || line.contains(".expect(") {
            findings.push(Finding { severity: Severity::Medium, line: n, rule: "unwrap",
                message: "unwrap/expect can panic; propagate or handle the error".into() });
        }
        if line.contains("panic!(") || lower.contains("todo!(") || lower.contains("unimplemented!(") {
            findings.push(Finding { severity: Severity::High, line: n, rule: "panic",
                message: "explicit panic / unimplemented path in reviewed code".into() });
        }
        if lower.contains("unsafe ") || lower.contains("unsafe{") || lower.contains("unsafe {") {
            findings.push(Finding { severity: Severity::High, line: n, rule: "unsafe",
                message: "unsafe block: verify invariants and document why it is sound".into() });
        }
        if (lower.contains("println!") || lower.contains("console.log") || lower.contains("dbg!"))
            && !lower.contains("test") {
            findings.push(Finding { severity: Severity::Info, line: n, rule: "debug-output",
                message: "debug print left in code".into() });
        }
        if line.chars().count() > 120 {
            findings.push(Finding { severity: Severity::Low, line: n, rule: "long-line",
                message: format!("line is {} chars (>120)", line.chars().count()) });
        }
        if lower.contains("clone()") && lower.matches("clone()").count() >= 2 {
            findings.push(Finding { severity: Severity::Low, line: n, rule: "clone-heavy",
                message: "multiple clones on one line; check ownership/borrowing".into() });
        }
    }

    findings.extend(long_functions(&lines, 50));

    if fn_count > 0 && !has_tests {
        findings.push(Finding { severity: Severity::Medium, line: 0, rule: "missing-tests",
            message: format!("{fn_count} function(s) but no tests found in this file") });
    }
    if lines.len() > 800 {
        findings.push(Finding { severity: Severity::Low, line: 0, rule: "large-file",
            message: format!("file is {} lines; consider splitting into modules", lines.len()) });
    }
    findings.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.line.cmp(&b.line)));
    findings
}

fn verdict(findings: &[Finding]) -> &'static str {
    match findings.iter().map(|f| f.severity).max() {
        Some(Severity::Critical) | Some(Severity::High) => "REQUEST CHANGES",
        Some(Severity::Medium) => "COMMENT (address medium findings)",
        _ => "APPROVE (only minor/no findings)",
    }
}

const SAMPLE: &str = r#"+fn fetch_user(id: u64) -> String {
+    let api_key = "sk-live-1234567890abcdef";
+    // TODO: add caching before launch
+    let raw = read_cache(id).unwrap();
+    println!("debug raw={raw}");
+    format!("user {id}: {raw}")
+}
"#;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let (label, source) = if let Some(path) = args.first() {
        match fs::read_to_string(path) {
            Ok(s) => (path.clone(), s),
            Err(e) => { eprintln!("cannot read {path}: {e}"); std::process::exit(2); }
        }
    } else {
        ("<built-in sample diff>".to_string(), SAMPLE.to_string())
    };
    // For diffs, review added lines with the leading '+' stripped.
    let cleaned: String = source.lines()
        .map(|l| l.strip_prefix('+').unwrap_or(l))
        .collect::<Vec<_>>().join("\n");
    let findings = review(&cleaned);

    println!("== Code review: {label} ({} lines) ==", cleaned.lines().count());
    if findings.is_empty() { println!("No findings. Nice."); }
    for f in &findings {
        let at = if f.line == 0 { "file".to_string() } else { format!("line {}", f.line) };
        println!("[{:<8}] {:<7} {:<18} {}", f.severity.label(), at, f.rule, f.message);
    }
    let count = |s: Severity| findings.iter().filter(|f| f.severity == s).count();
    println!("\nSummary: {} critical, {} high, {} medium, {} low, {} info",
             count(Severity::Critical), count(Severity::High), count(Severity::Medium),
             count(Severity::Low), count(Severity::Info));
    println!("Verdict: {}", verdict(&findings));
    println!("Note: heuristic only — not a substitute for human review or a real linter.");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flags_secret_and_redacts_it() {
        let f = review("let password = \"hunter2hunter2\";\nfn a() {}");
        let secret = f.iter().find(|x| x.rule == "hardcoded-secret").unwrap();
        assert_eq!(secret.severity, Severity::Critical);
        assert!(!secret.message.contains("hunter2hunter2"));
        assert!(secret.message.contains("[redacted]"));
    }
    #[test]
    fn flags_unwrap_todo_and_missing_tests() {
        let f = review("fn a() { let x = y.unwrap(); } // TODO fix");
        assert!(f.iter().any(|x| x.rule == "unwrap"));
        assert!(f.iter().any(|x| x.rule == "todo"));
        assert!(f.iter().any(|x| x.rule == "missing-tests"));
        assert_eq!(verdict(&f), "COMMENT (address medium findings)");
    }
    #[test]
    fn clean_code_with_tests_passes() {
        let src = "fn add(a: i32, b: i32) -> i32 { a + b }\n#[test] fn t() { assert_eq!(add(1,2),3); }";
        assert!(review(src).is_empty());
    }
}
