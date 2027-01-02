//! WMO group file naming conventions.

/// Archive path for a WMO group file (`root_000.wmo`, `root_001.wmo`, ...).
#[must_use]
pub fn group_file_name(root_name: &str, index: usize) -> Option<String> {
    let normalized = root_name.replace('/', "\\");
    let lower = normalized.to_ascii_lowercase();
    if lower.ends_with(".wmo") {
        Some(format!(
            "{}_{index:03}.wmo",
            &normalized[..normalized.len() - 4]
        ))
    } else {
        None
    }
}

/// Parse the group index from a `<root>_NNN.wmo` filename for `root_name`.
#[must_use]
pub fn group_index_from_file_name(root_name: &str, file_name: &str) -> Option<usize> {
    let root_stem = strip_wmo_suffix(file_base_name(root_name))?;
    let candidate_stem = strip_wmo_suffix(file_base_name(file_name))?;
    let (candidate_root, index) = candidate_stem.rsplit_once('_')?;
    if !candidate_root.eq_ignore_ascii_case(root_stem)
        || index.len() != 3
        || !index.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    index.parse().ok()
}

fn file_base_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn strip_wmo_suffix(name: &str) -> Option<&str> {
    let start = name.len().checked_sub(4)?;
    name.get(start..)?
        .eq_ignore_ascii_case(".wmo")
        .then(|| &name[..start])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_group_file_names() {
        assert_eq!(
            group_file_name("World\\Stormwind.wmo", 7).as_deref(),
            Some("World\\Stormwind_007.wmo")
        );
        assert_eq!(
            group_index_from_file_name("World\\Stormwind.wmo", "stormwind_007.WMO"),
            Some(7)
        );
        assert_eq!(
            group_index_from_file_name("Stormwind.wmo", "Stormwind_00.wmo"),
            None
        );
    }
}
