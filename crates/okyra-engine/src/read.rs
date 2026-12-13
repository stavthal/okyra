//! `read`: the page's main content as clean text, through dom_smoothie, a
//! Rust port of Mozilla's Readability (Firefox Reader View).
//!
//! Cuts tokens: an article page reads as its title and paragraphs, without
//! menus, cookie banners, share buttons and footers. A page with no article
//! (a list, a dashboard) falls back to its visible text.

use dom_smoothie::{Config, Readability, TextMode};

/// Characters returned when the caller sets no limit.
pub const READ_LIMIT: usize = 20_000;

/// Title and main text of `html`, or None when no article stands out.
pub fn main_text(html: &str, url: &str) -> Option<(String, String)> {
    let config = Config {
        text_mode: TextMode::Formatted,
        ..Config::default()
    };
    let mut reader = Readability::new(html, Some(url), Some(config)).ok()?;
    let article = reader.parse().ok()?;
    let text = tidy(&article.text_content);
    (!text.is_empty()).then(|| (article.title.trim().to_owned(), text))
}

/// Trims lines and keeps at most one blank line between paragraphs.
pub fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if blank {
            out.push('\n');
            blank = false;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out
}

/// The text as `read` prints it: title, a blank line, the text, cut at
/// `limit` characters with a note saying how much was left out.
pub fn render(title: &str, text: &str, limit: usize) -> String {
    let mut out = String::new();
    if !title.is_empty() {
        out.push_str(title);
        out.push_str("\n\n");
    }
    let total = text.chars().count();
    if total <= limit {
        out.push_str(text);
    } else {
        out.extend(text.chars().take(limit));
        out.push_str(&format!(
            "\n… {} more characters, raise --max-chars to see them",
            total - limit
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARTICLE: &str = r#"<!doctype html><html><head><title>Rust 2026 | Example News</title></head>
<body>
<nav><a href="/">Home</a> <a href="/world">World</a> <a href="/tech">Tech</a></nav>
<div class="cookie-banner">We use cookies. <button>Accept</button></div>
<article>
  <h1>Rust 2026 ships faster builds</h1>
  <p>The Rust project released a new edition today. Compile times dropped by a third on large
  workspaces, according to the release notes published by the compiler team this morning.</p>
  <p>Developers who tried the beta reported smaller binaries and clearer error messages. The team
  said the work took two years and involved more than four hundred contributors worldwide.</p>
  <p>The next release is planned for the spring, with a focus on async closures, better tooling
  for embedded targets and a faster linker on every platform that the project supports.</p>
</article>
<aside><h3>Share</h3><a>Facebook</a> <a>X</a></aside>
<footer>Copyright Example News. Terms. Privacy.</footer>
</body></html>"#;

    #[test]
    fn keeps_the_article_and_drops_the_chrome() {
        let (title, text) = main_text(ARTICLE, "https://news.example.com/rust").expect("article");
        assert!(title.contains("Rust 2026"), "{title}");
        assert!(text.contains("Compile times dropped by a third"), "{text}");
        assert!(text.contains("faster linker"), "{text}");
        for noise in [
            "We use cookies",
            "Facebook",
            "Copyright Example News",
            "World",
        ] {
            assert!(!text.contains(noise), "{noise:?} in {text}");
        }
    }

    #[test]
    fn a_page_without_an_article_gives_nothing() {
        let html = "<html><body><button>OK</button></body></html>";
        assert_eq!(main_text(html, "https://example.com/"), None);
    }

    #[test]
    fn tidy_trims_lines_and_collapses_blank_runs() {
        assert_eq!(
            tidy("  one \n\n\n\n two\n  \nthree  \n\n"),
            "one\n\ntwo\n\nthree"
        );
    }

    #[test]
    fn render_cuts_long_text_and_says_how_much() {
        let out = render("T", "abcdef", 4);
        assert_eq!(
            out,
            "T\n\nabcd\n… 2 more characters, raise --max-chars to see them"
        );
        assert_eq!(render("", "abc", 10), "abc");
    }
}
