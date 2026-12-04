//! The diff of a pull request as a review surface: one block per file, a `+` on every line that
//! can take a comment, and the conversations of the forge under the lines they are about.
//! Pure functions that return HTML; everything that came from a platform is escaped here.

use std::collections::HashMap;

use gitkraft_platforms::diffpos::{self, Side};
use gitkraft_platforms::model::ReviewThread;

use crate::markdown;
use crate::render::esc;

fn side_name(s: Side) -> &'static str {
    if s == Side::Old { "old" } else { "new" }
}

/// One conversation: its comments, a reply box, and a button to resolve or reopen it.
/// `index` makes the anchor `#t{index}` that links point at.
#[must_use]
pub fn thread_html(
    t: &ReviewThread,
    index: usize,
    ago: &dyn Fn(Option<chrono::DateTime<chrono::Utc>>) -> String,
    with_location: bool,
) -> String {
    let mut o = String::new();
    let state = if t.resolved { " resolved" } else { "" };
    let n = t.comments.len();
    o.push_str(&format!(
        "<div class=\"thread{state}\" id=\"t{index}\" data-thread=\"{}\">",
        esc(&t.id)
    ));
    if t.resolved {
        o.push_str(&format!(
            "<details class=\"tres\"><summary>✔ Resolved conversation · {} comment{}</summary>",
            n,
            if n == 1 { "" } else { "s" }
        ));
    }
    if with_location {
        let line = t.line.map(|l| format!(":{l}")).unwrap_or_default();
        o.push_str(&format!(
            "<div class=\"thead\"><a href=\"?tab=diff#t{index}\" class=\"tloc\">{}{}</a></div>",
            esc(&t.path),
            line
        ));
    }
    if t.outdated {
        o.push_str("<div class=\"tbadge\">Outdated: the code changed since this was written</div>");
    }
    for c in &t.comments {
        o.push_str(&format!(
            "<div class=\"tc\"><b>{}</b> <span class=\"meta small\">{}</span><div class=\"md\">{}</div></div>",
            esc(&c.author.login),
            esc(&ago(c.created_at)),
            markdown::to_html(&c.body)
        ));
    }
    o.push_str("<div class=\"tact\">");
    o.push_str("<textarea class=\"treply\" rows=\"1\" placeholder=\"Reply…\" aria-label=\"Reply to this conversation\"></textarea>");
    o.push_str("<div class=\"bar\"><button type=\"button\" class=\"primary\" onclick=\"gkReply(this,false)\">Reply</button>");
    if t.resolved {
        o.push_str("<button type=\"button\" onclick=\"gkResolve(this,false)\">Reopen conversation</button>");
    } else {
        o.push_str("<button type=\"button\" onclick=\"gkReply(this,true)\">Reply and resolve</button><button type=\"button\" onclick=\"gkResolve(this,true)\">Resolve conversation</button>");
    }
    o.push_str("</div></div>");
    if t.resolved {
        o.push_str("</details>");
    }
    o.push_str("</div>");
    o
}

/// The result of laying a diff out.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Laid {
    /// The HTML of the file blocks.
    pub html: String,
    /// Indexes (into the threads given) of conversations whose line is not in the visible diff.
    pub loose: Vec<usize>,
    /// Number of files.
    pub files: usize,
}

/// Lays out `diff` (at most `max_lines` of it) with `threads` under their lines.
#[must_use]
pub fn diff_html(
    diff: &str,
    threads: &[ReviewThread],
    max_lines: usize,
    ago: &dyn Fn(Option<chrono::DateTime<chrono::Utc>>) -> String,
) -> Laid {
    let pos = diffpos::positions(diff);
    let mut by_line: HashMap<(&str, Side, u32), Vec<usize>> = HashMap::new();
    for (i, t) in threads.iter().enumerate() {
        if let Some(l) = t.line {
            by_line
                .entry((t.path.as_str(), t.side, l))
                .or_default()
                .push(i);
        }
    }
    let mut placed = vec![false; threads.len()];
    // Split into files first, so each block can say how big it is.
    let lines: Vec<&str> = diff.lines().take(max_lines).collect();
    let mut starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("diff --git "))
        .map(|(i, _)| i)
        .collect();
    if starts.first() != Some(&0) && !lines.is_empty() {
        starts.insert(0, 0);
    }
    let mut html = String::new();
    let mut list = String::new();
    for (n, &from) in starts.iter().enumerate() {
        let to = starts.get(n + 1).copied().unwrap_or(lines.len());
        let path = pos
            .get(from..to)
            .and_then(|p| p.iter().find_map(|d| d.path.clone()))
            .unwrap_or_else(|| {
                lines[from]
                    .rsplit_once(" b/")
                    .map_or("(diff)", |(_, p)| p)
                    .to_string()
            });
        let add = lines[from..to]
            .iter()
            .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
            .count();
        let del = lines[from..to]
            .iter()
            .filter(|l| l.starts_with('-') && !l.starts_with("---"))
            .count();
        let mut body = String::new();
        let mut file_threads = 0usize;
        for (i, l) in lines.iter().enumerate().take(to).skip(from) {
            let l = *l;
            if l.starts_with("diff --git ")
                || l.starts_with("index ")
                || l.starts_with("--- ")
                || l.starts_with("+++ ")
            {
                continue;
            }
            let class = crate::pages::diff_class(l);
            let anchor = pos.get(i).and_then(diffpos::DiffPos::anchor);
            match anchor {
                Some(a) => {
                    body.push_str(&format!(
                        "<div class=\"dl {class}\" data-i=\"{i}\" data-path=\"{}\" data-line=\"{}\" data-side=\"{}\"><span class=\"no\">{}</span><span class=\"tx\">{}</span><button type=\"button\" class=\"plus\" title=\"Comment on this line\" aria-label=\"Comment on line {}\">+</button></div>",
                        esc(&a.path),
                        a.line,
                        side_name(a.side),
                        a.line,
                        esc(l),
                        a.line
                    ));
                    if let Some(ts) = by_line.get(&(a.path.as_str(), a.side, a.line)) {
                        for &t in ts {
                            placed[t] = true;
                            file_threads += 1;
                            body.push_str(&thread_html(&threads[t], t, ago, false));
                        }
                    }
                }
                None => body.push_str(&format!(
                    "<div class=\"dl {class}\"><span class=\"no\"></span><span class=\"tx\">{}</span></div>",
                    esc(l)
                )),
            }
        }
        let badge = if file_threads > 0 {
            format!(" <span class=\"fthreads\">💬 {file_threads}</span>")
        } else {
            String::new()
        };
        list.push_str(&format!(
            "<a href=\"#f{n}\"><span class=\"fname\">{}</span> <span class=\"fstat\"><b class=\"a\">+{add}</b> <b class=\"d\">−{del}</b></span>{badge}</a>",
            esc(&path)
        ));
        html.push_str(&format!(
            "<details class=\"file\" id=\"f{n}\" open><summary><span class=\"fname\">{}</span> <span class=\"fstat\"><b class=\"a\">+{add}</b> <b class=\"d\">−{del}</b></span>{badge}</summary><div class=\"diff\">{body}</div></details>",
            esc(&path)
        ));
    }
    if starts.len() > 1 {
        html = format!("<nav class=\"filelist\" aria-label=\"Files changed\">{list}</nav>{html}");
    }
    let loose = placed
        .iter()
        .enumerate()
        .filter(|(_, p)| !**p)
        .map(|(i, _)| i)
        .collect();
    Laid {
        html,
        loose,
        files: starts.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitkraft_platforms::model::{Comment, User};

    const DIFF: &str = "diff --git a/a.rs b/a.rs\nindex 1..2 100644\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n ctx\n-old <i>\n+new\ndiff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-x\n+y\n";

    fn thread(path: &str, line: u32, side: Side, resolved: bool) -> ReviewThread {
        ReviewThread {
            id: "T<1>".into(),
            path: path.into(),
            line: Some(line),
            side,
            resolved,
            outdated: false,
            comments: vec![Comment {
                id: 1,
                author: User {
                    login: "bob<b>".into(),
                    avatar_url: None,
                },
                body: "needs <script>x</script> **care**".into(),
                created_at: None,
                parent: None,
            }],
        }
    }

    fn ago(_: Option<chrono::DateTime<chrono::Utc>>) -> String {
        "1h ago".into()
    }

    #[test]
    fn each_file_gets_a_block_with_counts_and_only_commentable_lines_get_a_plus() {
        let l = diff_html(DIFF, &[], 100, &ago);
        assert_eq!(l.files, 2);
        assert!(l.html.contains("<nav class=\"filelist\""));
        assert!(l.html.contains("+1</b> <b class=\"d\">−1"));
        assert!(
            l.html
                .contains("data-path=\"a.rs\" data-line=\"2\" data-side=\"old\"")
        );
        assert!(
            l.html
                .contains("data-path=\"b.rs\" data-line=\"1\" data-side=\"new\"")
        );
        assert!(l.html.contains("−old &lt;i&gt;") || l.html.contains("-old &lt;i&gt;"));
        assert!(!l.html.contains("diff --git") && !l.html.contains("index 1"));
        // the hunk header cannot be commented on
        let hunk = l.html.split("class=\"dl hunk\"").nth(1).expect("hunk");
        assert!(!hunk.split("</div>").next().expect("line").contains("plus"));
    }

    #[test]
    fn a_conversation_sits_under_its_line_and_unplaceable_ones_are_reported_loose() {
        let ts = [
            thread("a.rs", 2, Side::Old, false),
            thread("a.rs", 99, Side::New, false),
            thread("gone.rs", 1, Side::New, false),
        ];
        let l = diff_html(DIFF, &ts, 100, &ago);
        let under = l
            .html
            .split("data-line=\"2\" data-side=\"old\"")
            .nth(1)
            .expect("line");
        assert!(
            under.contains("id=\"t0\""),
            "thread 0 follows the removed line 2"
        );
        assert_eq!(l.loose, [1, 2]);
        assert!(l.html.contains("💬 1"));
    }

    #[test]
    fn thread_text_is_escaped_and_resolved_ones_fold_and_can_be_reopened() {
        let open = thread_html(&thread("a.rs", 1, Side::New, false), 3, &ago, true);
        assert!(
            !open.contains("<script>") && !open.contains("bob<b>"),
            "{open}"
        );
        assert!(open.contains("bob&lt;b&gt;") && open.contains("T&lt;1&gt;"));
        assert!(open.contains("Reply and resolve") && open.contains("Resolve conversation"));
        assert!(open.contains("a.rs") && open.contains("#t3"));
        let done = thread_html(&thread("a.rs", 1, Side::New, true), 0, &ago, false);
        assert!(done.contains("<details class=\"tres\"") && done.contains("Reopen conversation"));
        assert!(!done.contains("Reply and resolve"));
    }

    #[test]
    fn a_long_diff_is_cut_and_an_empty_one_has_no_files() {
        let cut = diff_html(DIFF, &[], 7, &ago);
        assert_eq!(cut.files, 1, "the second file starts after the cut");
        let none = diff_html("", &[], 100, &ago);
        assert_eq!((none.files, none.html.as_str()), (0, ""));
    }
}
