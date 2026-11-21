//! Shared track ordering (SYNC-154/156 user rule).
//!
//! Audio tracks and caption tracks share one order: the default track
//! first, other embedded (manual / original-medium) tracks next, and
//! auto-generated tracks last (auto-dubbed audio, automatic captions).
//! Within each bucket tracks sort by language tag for determinism. The
//! server applies this order when it builds each list; clients must not
//! re-sort.

/// Order `items` default-first, embedded-next, auto-generated-last.
///
/// `default_index` is the pre-selected default (clamped into range);
/// `is_auto` marks auto-generated entries (dubbed-auto audio, automatic
/// captions); `lang` is the sort key inside each bucket (usually the
/// language tag, else `""`). The default stays first even when it is
/// itself auto-generated.
pub fn order_tracks<T>(
    items: Vec<T>,
    default_index: usize,
    is_auto: impl Fn(&T) -> bool,
    lang: impl Fn(&T) -> String,
) -> Vec<T> {
    if items.is_empty() {
        return items;
    }
    let mut items = items;
    let at = default_index.min(items.len() - 1);
    let default = items.remove(at);
    let mut embedded: Vec<T> = Vec::new();
    let mut automatic: Vec<T> = Vec::new();
    for item in items {
        if is_auto(&item) {
            automatic.push(item);
        } else {
            embedded.push(item);
        }
    }
    embedded.sort_by_key(|a| lang(a));
    automatic.sort_by_key(|a| lang(a));
    let mut out = Vec::with_capacity(embedded.len() + automatic.len() + 1);
    out.push(default);
    out.extend(embedded);
    out.extend(automatic);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(lang: &str, auto: bool) -> (String, bool) {
        (lang.to_owned(), auto)
    }

    #[test]
    fn default_first_embedded_next_auto_last() {
        let tracks = vec![
            item("ar", true),
            item("es", false),
            item("en", false),
            item("de", true),
        ];
        let ordered = order_tracks(tracks, 2, |t| t.1, |t| t.0.clone());
        let langs: Vec<&str> = ordered.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(langs, vec!["en", "es", "ar", "de"]);
    }

    #[test]
    fn auto_default_stays_first() {
        let tracks = vec![item("en", false), item("ar", true)];
        let ordered = order_tracks(tracks, 1, |t| t.1, |t| t.0.clone());
        let langs: Vec<&str> = ordered.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(langs, vec!["ar", "en"]);
    }
}
