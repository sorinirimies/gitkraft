//! Markdown to HTML for PR, issue and comment bodies.
//!
//! Everything is escaped before any tag is added, raw HTML in the source is shown as text, and only
//! `http`, `https` and `mailto` links become links, so a body from a platform can be put into the
//! page as is. It covers what bodies use: headings, lists, task lists, quotes, fenced code, rules,
//! tables are left as text, and bold, italic, code and links inline. It never fails.

use crate::render::esc;

/// Renders `md` to an HTML fragment.
pub fn to_html(md: &str) -> String {
    let md = strip_comments(md);
    let mut out = String::new();
    let mut para: Vec<String> = Vec::new();
    let mut list: Option<&'static str> = None;
    let mut quote: Vec<String> = Vec::new();
    let mut lines = md.lines().peekable();
    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            flush(&mut out, &mut para, &mut list, &mut quote);
            let fence: String = t.chars().take(3).collect();
            let mut code = String::new();
            for inner in lines.by_ref() {
                if inner.trim_start().starts_with(&fence) {
                    break;
                }
                code.push_str(&esc(inner));
                code.push('\n');
            }
            if t.trim_start_matches(['`', '~']).trim() == "suggestion" {
                out.push_str(&format!(
                    "<div class=\"sugg\"><div class=\"sugglabel\">Suggested change</div><pre class=\"code\">{code}</pre></div>"
                ));
            } else {
                out.push_str(&format!("<pre class=\"code\">{code}</pre>"));
            }
            continue;
        }
        if let Some(q) = t.strip_prefix('>') {
            flush_text(&mut out, &mut para, &mut list);
            quote.push(q.strip_prefix(' ').unwrap_or(q).to_string());
            continue;
        }
        if !quote.is_empty() {
            flush_quote(&mut out, &mut quote);
        }
        if t.is_empty() {
            flush_text(&mut out, &mut para, &mut list);
            continue;
        }
        if is_rule(t) {
            flush_text(&mut out, &mut para, &mut list);
            out.push_str("<hr>");
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            flush_text(&mut out, &mut para, &mut list);
            // a body's `#` is a section, not the page title: start at h3
            let level = (hashes + 2).min(6);
            out.push_str(&format!(
                "<h{level}>{}</h{level}>",
                inline(t[hashes..].trim())
            ));
            continue;
        }
        if let Some((tag, item)) = list_item(t) {
            if !para.is_empty() {
                flush_text(&mut out, &mut para, &mut list);
            }
            if list != Some(tag) {
                if let Some(old) = list.take() {
                    out.push_str(&format!("</{old}>"));
                }
                out.push_str(&format!("<{tag}>"));
                list = Some(tag);
            }
            out.push_str(&format!("<li>{}</li>", task(item)));
            continue;
        }
        if list.is_some() {
            flush_text(&mut out, &mut para, &mut list);
        }
        para.push(line.trim().to_string());
    }
    flush(&mut out, &mut para, &mut list, &mut quote);
    out
}

fn flush(
    out: &mut String,
    para: &mut Vec<String>,
    list: &mut Option<&'static str>,
    q: &mut Vec<String>,
) {
    flush_text(out, para, list);
    flush_quote(out, q);
}

fn flush_text(out: &mut String, para: &mut Vec<String>, list: &mut Option<&'static str>) {
    if let Some(tag) = list.take() {
        out.push_str(&format!("</{tag}>"));
    }
    if !para.is_empty() {
        out.push_str(&format!("<p>{}</p>", inline(&para.join("\n"))));
        para.clear();
    }
}

fn flush_quote(out: &mut String, quote: &mut Vec<String>) {
    if !quote.is_empty() {
        out.push_str(&format!(
            "<blockquote>{}</blockquote>",
            to_html(&quote.join("\n"))
        ));
        quote.clear();
    }
}

fn is_rule(t: &str) -> bool {
    let c = t.chars().next().unwrap_or(' ');
    matches!(c, '-' | '*' | '_')
        && t.chars().filter(|x| !x.is_whitespace()).count() >= 3
        && t.chars().all(|x| x == c || x.is_whitespace())
}

/// `- x`, `* x`, `+ x` or `1. x`: the list tag and the item text.
fn list_item(t: &str) -> Option<(&'static str, &str)> {
    for p in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(p) {
            return Some(("ul", rest));
        }
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits < 10 {
        let rest = &t[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some(("ol", rest));
        }
    }
    None
}

fn task(item: &str) -> String {
    for (mark, glyph) in [("[ ] ", "☐"), ("[x] ", "☑"), ("[X] ", "☑")] {
        if let Some(rest) = item.strip_prefix(mark) {
            return format!("{glyph} {}", inline(rest));
        }
    }
    inline(item)
}

fn strip_comments(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn safe_url(u: &str) -> bool {
    let l = u.trim().to_ascii_lowercase();
    l.starts_with("https://") || l.starts_with("http://") || l.starts_with("mailto:")
}

/// The inline styles of one paragraph, escaped.
pub fn inline(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let rest = |from: usize| chars[from..].iter().collect::<String>();
        match c {
            '`' => {
                if let Some(end) = find(&chars, i + 1, "`") {
                    let code: String = chars[i + 1..end].iter().collect();
                    out.push_str(&format!("<code>{}</code>", esc(&code)));
                    i = end + 1;
                    continue;
                }
            }
            '*' if chars.get(i + 1) == Some(&'*') => {
                if let Some(end) = find(&chars, i + 2, "**")
                    && end > i + 2
                {
                    let inner: String = chars[i + 2..end].iter().collect();
                    out.push_str(&format!("<strong>{}</strong>", inline(&inner)));
                    i = end + 2;
                    continue;
                }
            }
            '*' | '_' => {
                // an emphasis opens at a word start and closes before a word end
                let opens = chars.get(i + 1).is_some_and(|n| !n.is_whitespace())
                    && (i == 0 || !chars[i - 1].is_alphanumeric());
                if opens
                    && let Some(end) = find(&chars, i + 1, &c.to_string())
                    && end > i + 1
                    && !chars[end - 1].is_whitespace()
                {
                    let inner: String = chars[i + 1..end].iter().collect();
                    out.push_str(&format!("<em>{}</em>", inline(&inner)));
                    i = end + 1;
                    continue;
                }
            }
            '!' if chars.get(i + 1) == Some(&'[') => {
                if let Some((label, _, next)) = link_at(&chars, i + 1) {
                    out.push_str(&format!(
                        "<span class=\"mu\">🖼 {}</span>",
                        esc(if label.is_empty() { "image" } else { &label })
                    ));
                    i = next;
                    continue;
                }
            }
            '[' => {
                if let Some((label, url, next)) = link_at(&chars, i)
                    && safe_url(&url)
                {
                    out.push_str(&format!(
                        "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a>",
                        esc(url.trim()),
                        inline(&label)
                    ));
                    i = next;
                    continue;
                }
            }
            'h' => {
                let r = rest(i);
                if (r.starts_with("https://") || r.starts_with("http://"))
                    && (i == 0 || !chars[i - 1].is_alphanumeric())
                {
                    let len = r
                        .chars()
                        .take_while(|c| !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | ')'))
                        .count();
                    let url: String = r.chars().take(len).collect();
                    let url = url.trim_end_matches(['.', ',', ';', ':', '!', '?']);
                    out.push_str(&format!(
                        "<a href=\"{u}\" target=\"_blank\" rel=\"noopener noreferrer\">{u}</a>",
                        u = esc(url)
                    ));
                    i += url.chars().count();
                    continue;
                }
            }
            _ => {}
        }
        out.push_str(&esc(&c.to_string()));
        i += 1;
    }
    out
}

fn find(chars: &[char], from: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    (from..chars.len().saturating_sub(p.len() - 1)).find(|&j| chars[j..j + p.len()] == p[..])
}

/// `[label](url)` starting at `i`: label, url and the index after it.
fn link_at(chars: &[char], i: usize) -> Option<(String, String, usize)> {
    let close = find(chars, i + 1, "](")?;
    let end = find(chars, close + 2, ")")?;
    let label: String = chars[i + 1..close].iter().collect();
    let target: String = chars[close + 2..end].iter().collect();
    let url = target.split_whitespace().next()?.trim_matches(['<', '>']);
    Some((label, url.to_string(), end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_html_is_shown_as_text_never_as_markup() {
        let h = to_html("<script>alert(1)</script> <img src=x onerror=y>");
        assert!(!h.contains("<script>") && !h.contains("<img"), "{h}");
        assert!(h.contains("&lt;script&gt;"));
    }

    #[test]
    fn a_suggestion_block_is_labelled_and_still_escaped() {
        let h = to_html("```suggestion\nlet a = <b>;\n```");
        assert!(
            h.contains("Suggested change") && h.contains("&lt;b&gt;"),
            "{h}"
        );
        assert!(!to_html("```rust\nx\n```").contains("Suggested change"));
    }

    #[test]
    fn only_web_and_mail_links_become_links() {
        let h = to_html("[a](https://x.dev/p?q=1&r=2) [b](javascript:alert(1)) [c](mailto:a@b.c)");
        assert!(h.contains("href=\"https://x.dev/p?q=1&amp;r=2\""), "{h}");
        assert!(h.contains("href=\"mailto:a@b.c\""));
        assert!(!h.contains("href=\"javascript"), "{h}");
    }

    #[test]
    fn a_quote_in_a_link_cannot_leave_the_attribute() {
        let h = to_html("[a](https://x.dev/\"onmouseover=\"y)");
        assert!(!h.contains("\" onmouseover"), "{h}");
        assert!(!h.contains("\"onmouseover=\"y\""), "{h}");
    }

    #[test]
    fn blocks_headings_lists_tasks_quotes_rules_and_code() {
        let md = "# Title\n\nText with **bold**, *it* and `a<b`.\n\n- one\n- [x] done\n- [ ] todo\n\n1. first\n2. second\n\n> quoted\n> more\n\n---\n\n```rust\nlet a = 1 < 2;\n```\n";
        let h = to_html(md);
        assert!(h.contains("<h3>Title</h3>"), "{h}");
        assert!(h.contains("<strong>bold</strong>") && h.contains("<em>it</em>"));
        assert!(h.contains("<code>a&lt;b</code>"));
        assert!(
            h.contains("<ul><li>one</li><li>☑ done</li><li>☐ todo</li></ul>"),
            "{h}"
        );
        assert!(h.contains("<ol><li>first</li><li>second</li></ol>"));
        assert!(
            h.contains("<blockquote><p>quoted\nmore</p></blockquote>"),
            "{h}"
        );
        assert!(h.contains("<hr>"));
        assert!(
            h.contains("<pre class=\"code\">let a = 1 &lt; 2;\n</pre>"),
            "{h}"
        );
    }

    #[test]
    fn html_comments_and_images_are_dropped_and_bare_links_are_linked() {
        let h = to_html("<!-- template -->Hi ![shot](https://x/a.png) see https://x.dev/a.");
        assert!(!h.contains("template") && !h.contains("<img"), "{h}");
        assert!(h.contains("🖼 shot"));
        assert!(h.contains(">https://x.dev/a</a>."), "{h}");
    }

    #[test]
    fn unfinished_markup_and_odd_input_never_panic() {
        for s in [
            "**", "`", "[", "[a](", "![", "*", "_", "```", "> ", "- ", "1.", "# ", "é**é", "<!--",
            "[a]()", "\u{0}",
        ] {
            let _ = to_html(s);
        }
        assert_eq!(to_html(""), "");
        assert!(to_html("snake_case_name stays").contains("snake_case_name"));
    }
}
