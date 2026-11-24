//! `MEDIA__NO_PROXY` host matching for direct egress connections.
//!
//! Entries are comma-separated host names. `*` matches every host. A bare
//! entry (`example.com`) matches that host and its subdomains; an entry
//! starting with `.` (`.example.com`) matches the subdomains only. Matching
//! is case-insensitive and ignores a `:port` suffix on the entry: the egress
//! picks the upstream per target port, so the bypass decision is per host.

use std::collections::HashSet;

use crate::guard::normalize_hostname;

/// Parsed `MEDIA__NO_PROXY` list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoProxy {
    all: bool,
    hosts: HashSet<String>,
    suffixes: Vec<String>,
}

impl NoProxy {
    /// Parse the comma-separated setting; empty entries are skipped.
    #[must_use]
    pub fn parse(raw: Option<&str>) -> Self {
        let mut matcher = Self::default();
        for entry in raw.unwrap_or_default().split(',') {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            if entry == "*" {
                matcher.all = true;
                continue;
            }
            let host = normalize_hostname(strip_port(entry));
            if host.is_empty() {
                continue;
            }
            if let Some(suffix) = host.strip_prefix('.') {
                if !suffix.is_empty() {
                    matcher.suffixes.push(format!(".{suffix}"));
                }
            } else {
                matcher.suffixes.push(format!(".{host}"));
                matcher.hosts.insert(host);
            }
        }
        matcher
    }

    /// True when `host` bypasses the upstream proxy.
    #[must_use]
    pub fn matches(&self, host: &str) -> bool {
        if self.all {
            return true;
        }
        let host = normalize_hostname(host);
        self.hosts.contains(&host)
            || self
                .suffixes
                .iter()
                .any(|suffix| host.ends_with(suffix.as_str()))
    }
}

/// Drop a `:port` suffix (`host:8080`, `[::1]:8080`); the egress decides per
/// host, not per port.
fn strip_port(entry: &str) -> &str {
    if let Some(rest) = entry.strip_prefix('[') {
        return rest.find(']').map_or(entry, |end| &entry[..=end + 1]);
    }
    if entry.matches(':').count() == 1 {
        return entry.split_once(':').map_or(entry, |(host, _)| host);
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::NoProxy;

    #[test]
    fn empty_list_matches_nothing() {
        assert_eq!(NoProxy::parse(None), NoProxy::default());
        assert!(!NoProxy::parse(None).matches("example.com"));
        assert!(!NoProxy::parse(Some(" , ,")).matches("example.com"));
    }

    #[test]
    fn wildcard_matches_every_host() {
        assert!(NoProxy::parse(Some("*")).matches("anything.example"));
    }

    #[test]
    fn bare_entry_matches_host_and_subdomains() {
        let list = NoProxy::parse(Some("example.com"));
        assert!(list.matches("example.com"));
        assert!(list.matches("EXAMPLE.COM."));
        assert!(list.matches("media.example.com"));
        assert!(!list.matches("notexample.com"));
        assert!(!list.matches("example.com.evil"));
    }

    #[test]
    fn dotted_entry_matches_subdomains_only() {
        let list = NoProxy::parse(Some(".example.com"));
        assert!(list.matches("media.example.com"));
        assert!(!list.matches("example.com"));
    }

    #[test]
    fn ports_are_ignored_and_entries_are_trimmed() {
        let list = NoProxy::parse(Some(" 127.0.0.1:8080 , [::1]:9000 "));
        assert!(list.matches("127.0.0.1"));
        assert!(list.matches("::1"));
        assert!(!list.matches("127.0.0.2"));
    }
}
