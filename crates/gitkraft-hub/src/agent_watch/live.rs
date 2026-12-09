//! What the agent prints while a routine runs, so a front-end can show it before the report exists.

use std::sync::Mutex;

const KEEP: usize = 40;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Forget the previous run's lines.
pub fn clear() {
    if let Ok(mut l) = LINES.lock() {
        l.clear();
    }
}

/// Add one printed line.
pub fn push(line: &str) {
    if let Ok(mut l) = LINES.lock() {
        l.push(line.trim_end().to_string());
        let extra = l.len().saturating_sub(KEEP);
        l.drain(..extra);
    }
}

/// The last `n` non-empty lines.
#[must_use]
pub fn tail(n: usize) -> Vec<String> {
    let Ok(l) = LINES.lock() else {
        return Vec::new();
    };
    let mut v: Vec<String> = l.iter().filter(|s| !s.trim().is_empty()).cloned().collect();
    let extra = v.len().saturating_sub(n);
    v.drain(..extra);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_lines_and_skips_blanks() {
        clear();
        for i in 0..50 {
            push(&format!("line {i}"));
            push("");
        }
        let t = tail(3);
        assert_eq!(t, ["line 47", "line 48", "line 49"]);
        clear();
        assert!(tail(3).is_empty());
    }
}
