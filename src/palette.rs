//! Command Palette query matching and ranking.
//!
//! The chrome UI uses the same scoring rules so results stay stable whether a
//! query is ranked in the overlay or in unit tests.

/// Kind of palette row, used as a stable tie-breaker after score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaletteKind {
    Tab,
    Action,
    Bookmark,
    History,
    Theme,
    Fallback,
}

impl PaletteKind {
    fn rank_bias(self) -> i32 {
        match self {
            PaletteKind::Tab => 40,
            PaletteKind::Action => 30,
            PaletteKind::Theme => 20,
            PaletteKind::Bookmark => 10,
            PaletteKind::History => 0,
            PaletteKind::Fallback => -20,
        }
    }
}

/// One searchable palette item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub id: String,
    pub kind: PaletteKind,
    pub title: String,
    pub subtitle: String,
}

/// Ranked match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteMatch {
    pub item: PaletteItem,
    pub score: i32,
}

/// Scores `query` against `text`. `None` means no match.
///
/// Ranking (higher is better):
/// * exact equality
/// * prefix
/// * substring
/// * in-order fuzzy subsequence
pub fn score_text(query: &str, text: &str) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let t = text.to_lowercase();
    if t.is_empty() {
        return None;
    }
    if t == q {
        return Some(1000);
    }
    if t.starts_with(&q) {
        return Some(800 - t.len().min(200) as i32);
    }
    if let Some(idx) = t.find(&q) {
        return Some(600 - (idx as i32).min(200) - (t.len() as i32 / 8));
    }
    fuzzy_score(&q, &t)
}

fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.chars().collect();
    let mut qi = 0;
    let mut first = None;
    let mut last = 0usize;
    let mut consecutive = 0i32;
    let mut best_run = 0i32;
    for (i, ch) in t.iter().enumerate() {
        if qi < q.len() && *ch == q[qi] {
            if first.is_none() {
                first = Some(i);
            }
            if qi > 0 && i == last + 1 {
                consecutive += 1;
                best_run = best_run.max(consecutive);
            } else {
                consecutive = 0;
            }
            last = i;
            qi += 1;
        }
    }
    if qi != q.len() {
        return None;
    }
    let start = first.unwrap_or(0) as i32;
    let span = (last.saturating_sub(first.unwrap_or(0)) + 1) as i32;
    Some(300 - start.min(80) - (span - q.len() as i32).max(0) + best_run * 4)
}

/// Best score of `query` against title then subtitle.
pub fn score_item(query: &str, item: &PaletteItem) -> Option<i32> {
    let title = score_text(query, &item.title);
    let subtitle = score_text(query, &item.subtitle).map(|s| s.saturating_sub(40));
    match (title, subtitle) {
        (Some(a), Some(b)) => Some(a.max(b) + item.kind.rank_bias()),
        (Some(a), None) => Some(a + item.kind.rank_bias()),
        (None, Some(b)) => Some(b + item.kind.rank_bias()),
        (None, None) => None,
    }
}

/// Filters and ranks items. Empty queries keep original order with kind bias.
pub fn rank_items(query: &str, items: &[PaletteItem]) -> Vec<PaletteMatch> {
    let mut matches: Vec<PaletteMatch> = items
        .iter()
        .filter_map(|item| {
            score_item(query, item).map(|score| PaletteMatch {
                item: item.clone(),
                score,
            })
        })
        .collect();
    matches.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.item.kind.cmp(&b.item.kind))
            .then_with(|| a.item.title.to_lowercase().cmp(&b.item.title.to_lowercase()))
    });
    matches
}

/// True when `query` looks like a navigable URL or host, not a search phrase.
pub fn looks_like_url(query: &str) -> bool {
    let s = query.trim();
    if s.is_empty() || s.contains(char::is_whitespace) {
        return false;
    }
    if s.contains("://") {
        return true;
    }
    if s.eq_ignore_ascii_case("localhost") || s.to_ascii_lowercase().starts_with("localhost:") {
        return true;
    }
    if s.starts_with("oxide:") || s.starts_with("about:") || s.starts_with("file:") {
        return true;
    }
    s.contains('.') && !s.starts_with('.') && !s.ends_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: PaletteKind, title: &str, subtitle: &str) -> PaletteItem {
        PaletteItem {
            id: id.into(),
            kind,
            title: title.into(),
            subtitle: subtitle.into(),
        }
    }

    #[test]
    fn exact_prefix_substring_and_fuzzy() {
        assert!(score_text("rust", "Rust").unwrap() > score_text("rust", "The Rust Book").unwrap());
        assert!(score_text("rust", "The Rust Book").unwrap() > score_text("rst", "Rust").unwrap());
        assert!(score_text("rlang", "Rust Language").is_some());
        assert!(score_text("zzz", "Rust").is_none());
        assert_eq!(score_text("", "anything"), Some(0));
    }

    #[test]
    fn ranks_tabs_above_history_for_same_title() {
        let items = vec![
            item("h", PaletteKind::History, "Rust docs", "https://docs.rs"),
            item("t", PaletteKind::Tab, "Rust docs", "https://docs.rs"),
            item("a", PaletteKind::Action, "New Tab", "Ctrl+T"),
        ];
        let ranked = rank_items("rust", &items);
        assert_eq!(ranked[0].item.id, "t");
        assert!(ranked.iter().any(|m| m.item.id == "h"));
        assert!(!ranked.iter().any(|m| m.item.id == "a"));
    }

    #[test]
    fn empty_query_keeps_all_items() {
        let items = vec![
            item("t", PaletteKind::Tab, "New Tab", "oxide://newtab"),
            item("a", PaletteKind::Action, "Settings", "Ctrl+,"),
            item("th", PaletteKind::Theme, "Theme: Forest Moss", "Built-in"),
            item("f", PaletteKind::Fallback, "Search DuckDuckGo for moss", "moss"),
        ];
        assert_eq!(rank_items("  ", &items).len(), 4);
    }

    #[test]
    fn url_detection() {
        assert!(looks_like_url("example.com"));
        assert!(looks_like_url("https://example.com/path"));
        assert!(looks_like_url("localhost:3000"));
        assert!(looks_like_url("oxide://settings"));
        assert!(!looks_like_url("rust lang"));
        assert!(!looks_like_url("oxide browser"));
        assert!(!looks_like_url(""));
    }

    #[test]
    fn subtitle_url_matches() {
        let items = vec![item(
            "b",
            PaletteKind::Bookmark,
            "Docs",
            "https://doc.rust-lang.org/book/",
        )];
        let ranked = rank_items("rust-lang", &items);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].item.id, "b");
    }

    #[test]
    fn theme_and_fallback_kinds_rank() {
        let items = vec![
            item("th", PaletteKind::Theme, "Forest Moss", "Built-in theme"),
            item("f", PaletteKind::Fallback, "Search DuckDuckGo for woodland", "forest moss query"),
        ];
        let ranked = rank_items("forest", &items);
        assert_eq!(ranked[0].item.kind, PaletteKind::Theme);
        assert!(ranked.iter().any(|m| m.item.kind == PaletteKind::Fallback));
    }
}
