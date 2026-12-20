use std::path::{Component, Path, PathBuf};

/// Returns `true` for any path containing adjacent `Generated/Redmine` components
/// (case-insensitive, including `Index.md` and other files or subdirectories).
pub fn protected(path: &Path) -> bool {
    let mut prev_generated = false;
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                if prev_generated
                    && seg
                        .to_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("redmine"))
                {
                    return true;
                }
                prev_generated = seg
                    .to_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("generated"));
            }
            _ => prev_generated = false,
        }
    }
    false
}

/// Derives `/vault/Notes/Redmine/<issue>.md` only from an absolute, clean
/// `/vault/Generated/Redmine/<project>/<issue>.md` summary path with positive
/// canonical `u64` IDs, no traversal, and a non-root vault path.
pub fn personal(summary: &Path) -> Option<PathBuf> {
    let (mut vault, _, issue) = parse_summary(summary)?;
    vault.push("Notes");
    vault.push("Redmine");
    vault.push(format!("{issue}.md"));
    Some(vault)
}

/// Generates minimal starting Markdown text for a personal note linked to a
/// valid Redmine summary path.
pub fn template(summary: &Path) -> Option<String> {
    let (_, project, issue) = parse_summary(summary)?;
    Some(format!(
        "# Issue #{issue}\n\n[[Generated/Redmine/{project}/{issue}|Redmine summary]]\n\n"
    ))
}

/// Proposes a sibling copy path (`Name (copy).md` for `1`, `Name (copy 2).md` for `2`, etc.),
/// retaining `.markdown` or the original extension while rejecting `0`, unsafe, or generated paths.
pub fn copy_path(original: &Path, number: u32) -> Option<PathBuf> {
    if number == 0 || has_control(original) || protected(original) {
        return None;
    }
    let bytes = original.as_os_str().as_encoded_bytes();
    if bytes.is_empty()
        || bytes.ends_with(b"/")
        || bytes.ends_with(b"/.")
        || bytes.ends_with(b"/..")
    {
        return None;
    }
    if original
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    let stem = original.file_stem()?;
    if stem.is_empty() || stem.to_str().is_some_and(|s| s.trim().is_empty()) {
        return None;
    }
    let mut name = stem.to_os_string();
    if number == 1 {
        name.push(" (copy)");
    } else {
        name.push(format!(" (copy {number})"));
    }
    if let Some(ext) = original.extension() {
        name.push(".");
        name.push(ext);
    }
    let candidate = original.with_file_name(name);
    if protected(&candidate) {
        return None;
    }
    Some(candidate)
}

fn parse_summary(summary: &Path) -> Option<(PathBuf, u64, u64)> {
    if !is_clean_abs(summary) {
        return None;
    }
    let normals: Vec<_> = summary
        .components()
        .filter_map(|c| match c {
            Component::Normal(seg) => Some(seg),
            _ => None,
        })
        .collect();
    // Require at least one vault directory component before Generated/Redmine/<project>/<issue>.md.
    if normals.len() < 5 {
        return None;
    }
    let split = normals.len() - 4;
    let tail = &normals[split..];
    if tail[0].to_str()? != "Generated" || tail[1].to_str()? != "Redmine" {
        return None;
    }
    let project = parse_canonical_id(tail[2].to_str()?)?;
    let issue_stem = tail[3].to_str()?.strip_suffix(".md")?;
    let issue = parse_canonical_id(issue_stem)?;

    let mut vault = PathBuf::from("/");
    for seg in &normals[..split] {
        vault.push(seg);
    }
    if protected(&vault) {
        return None;
    }
    Some((vault, project, issue))
}

fn is_clean_abs(path: &Path) -> bool {
    if !path.is_absolute() || has_control(path) {
        return false;
    }
    let bytes = path.as_os_str().as_encoded_bytes();
    let Some(rest) = bytes.strip_prefix(b"/") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .split(|&b| b == b'/')
            .all(|seg| !seg.is_empty() && seg != b"." && seg != b"..")
}

fn has_control(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.iter().any(|&b| b < 0x20 || b == 0x7f)
        || path
            .to_str()
            .is_some_and(|s| s.chars().any(char::is_control))
}

fn parse_canonical_id(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.is_empty() || b[0] == b'0' || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    s.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_detects_adjacent_generated_redmine_case_insensitively() {
        for yes in [
            "/vault/Generated/Redmine/7/1842.md",
            "/vault/Generated/Redmine/Index.md",
            "/vault/generated/redmine/Index.md",
            "/vault/GENERATED/REDMINE/other.txt",
            "/vault/Generated/Redmine",
            "Generated/Redmine/7/1842.md",
            "/vault/Generated/Generated/Redmine/1.md",
            "/vault/Generated/./Redmine/1.md",
        ] {
            assert!(protected(Path::new(yes)), "expected protected: {yes}");
        }
        for no in [
            "/vault/Notes/Redmine/1842.md",
            "/vault/Generated/Other/Redmine/1842.md",
            "/vault/Generated/1842.md",
            "/vault/Redmine/Generated/1842.md",
            "/vault/Generated/../Redmine/1842.md",
        ] {
            assert!(!protected(Path::new(no)), "expected unprotected: {no}");
        }
    }

    #[test]
    fn personal_and_template_accept_valid_summaries_and_reject_invalid() {
        let sum = Path::new("/vault/Generated/Redmine/7/1842.md");
        assert_eq!(
            personal(sum),
            Some(PathBuf::from("/vault/Notes/Redmine/1842.md"))
        );
        assert_eq!(
            template(sum),
            Some(String::from(
                "# Issue #1842\n\n[[Generated/Redmine/7/1842|Redmine summary]]\n\n"
            ))
        );

        let nested = Path::new("/org/My Vault ğ/Generated/Redmine/42/18446744073709551615.md");
        assert_eq!(
            personal(nested),
            Some(PathBuf::from(
                "/org/My Vault ğ/Notes/Redmine/18446744073709551615.md"
            ))
        );
        assert_eq!(
            template(nested),
            Some(String::from(
                "# Issue #18446744073709551615\n\n[[Generated/Redmine/42/18446744073709551615|Redmine summary]]\n\n"
            ))
        );

        for bad in [
            "/Generated/Redmine/7/1842.md",
            "vault/Generated/Redmine/7/1842.md",
            "/vault/Generated/Redmine/Index.md",
            "/vault/generated/redmine/7/1842.md",
            "/vault/Generated/Redmine/0/1842.md",
            "/vault/Generated/Redmine/7/0.md",
            "/vault/Generated/Redmine/07/1842.md",
            "/vault/Generated/Redmine/7/01842.md",
            "/vault/Generated/Redmine/+7/1842.md",
            "/vault/Generated/Redmine/7/18446744073709551616.md",
            "/vault/Generated/Redmine/7/1842.markdown",
            "/vault/Generated/Redmine/7/1842",
            "/vault/Generated/Redmine/7/sub/1842.md",
            "/vault/../vault/Generated/Redmine/7/1842.md",
            "/vault/./Generated/Redmine/7/1842.md",
            "/vault//Generated/Redmine/7/1842.md",
            "/vault/Generated/Redmine/7/1842.md/",
            "/vault/Generated/Redmine/x/Generated/Redmine/7/1842.md",
            "/vault/Generated/Redmine/7/1842.md\n",
        ] {
            let p = Path::new(bad);
            assert_eq!(personal(p), None, "expected None personal for {bad}");
            assert_eq!(template(p), None, "expected None template for {bad}");
        }
    }

    #[test]
    fn copy_path_handles_numbers_extensions_and_rejects_unsafe() {
        assert_eq!(
            copy_path(Path::new("/vault/Notes/Name.md"), 1),
            Some(PathBuf::from("/vault/Notes/Name (copy).md"))
        );
        assert_eq!(
            copy_path(Path::new("/vault/Notes/Name.md"), 2),
            Some(PathBuf::from("/vault/Notes/Name (copy 2).md"))
        );
        assert_eq!(
            copy_path(Path::new("/vault/Notes/Name.markdown"), 1),
            Some(PathBuf::from("/vault/Notes/Name (copy).markdown"))
        );
        assert_eq!(
            copy_path(Path::new("/vault/Notes/Name.markdown"), 3),
            Some(PathBuf::from("/vault/Notes/Name (copy 3).markdown"))
        );
        assert_eq!(
            copy_path(Path::new("/vault/Notes/Name.txt"), 1),
            Some(PathBuf::from("/vault/Notes/Name (copy).txt"))
        );
        assert_eq!(
            copy_path(Path::new("/vault/Notes/Plain"), 2),
            Some(PathBuf::from("/vault/Notes/Plain (copy 2)"))
        );
        assert_eq!(
            copy_path(Path::new("Notes/Name.md"), 1),
            Some(PathBuf::from("Notes/Name (copy).md"))
        );

        assert_eq!(copy_path(Path::new("/vault/Notes/Name.md"), 0), None);
        for bad in [
            "/vault/Generated/Redmine/7/1842.md",
            "/vault/generated/redmine/Index.md",
            "/vault/Notes/../secret.md",
            "../Name.md",
            "/vault/Notes/",
            "/vault/Notes/.",
            "/vault/Notes/..",
            "/",
            ".",
            "..",
            "",
            "/vault/Notes/   .md",
            "/vault/Notes/bad\nname.md",
            "/vault/Notes/bad\0name.md",
        ] {
            assert_eq!(
                copy_path(Path::new(bad), 1),
                None,
                "expected None for {bad}"
            );
        }
    }
}
