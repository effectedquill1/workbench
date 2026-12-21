/// Matches whitespace-separated terms (in any order, case-insensitively) against
/// a project name or decimal ID.
///
/// Hash-prefixed tokens such as `#42` match only the exact numeric ID, never the name.
pub(super) fn matches(id: u64, name: &str, query: &str) -> bool {
    let id_str = id.to_string();
    let name_lower = name.to_lowercase();
    query.split_whitespace().all(|term| {
        if let Some(exact) = term.strip_prefix('#') {
            exact == id_str
        } else {
            let needle = term.to_lowercase();
            name_lower.contains(&needle) || id_str.contains(&needle)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn empty_and_multi_term_name_or_id_substrings() {
        assert!(matches(42, "Campus Portal", ""));
        assert!(matches(42, "Campus Portal", "   \t "));
        assert!(matches(42, "Campus Portal", "portal CAMP"));
        assert!(matches(1420, "Campus Portal", "42 portal"));
        assert!(matches(7, "Portal 42", "42"));
        assert!(matches(7, "C# Portal", "c#"));
        assert!(matches(7, "Öğrenci Portalı", "öğrenci"));
        assert!(!matches(42, "Campus Portal", "campus missing"));
    }

    #[test]
    fn hash_tokens_match_exact_id_only_never_name() {
        assert!(matches(42, "Campus Portal", "#42"));
        assert!(matches(42, "Campus Portal", "portal #42"));
        assert!(matches(42, "Campus Portal", "#42 CAMP"));
        assert!(!matches(142, "Campus Portal", "#42"));
        assert!(!matches(42, "Campus Portal", "#4"));
        assert!(!matches(42, "Campus Portal", "#042"));
        assert!(!matches(42, "Campus Portal", "#+42"));
        assert!(!matches(7, "Project #42", "#42"));
        assert!(!matches(42, "Campus #Portal", "#"));
        assert!(!matches(42, "Campus #Portal", "#portal"));
    }
}
