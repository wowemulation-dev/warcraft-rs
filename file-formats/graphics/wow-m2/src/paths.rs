//! M2 and skin path naming conventions.

/// Candidate archive paths for an M2/MDX reference.
#[must_use]
pub fn model_path_candidates(name: &str) -> Vec<String> {
    let normalized = name.replace('/', "\\");
    let lower = normalized.to_ascii_lowercase();
    if lower.ends_with(".mdx") {
        vec![
            format!("{}.m2", &normalized[..normalized.len() - 4]),
            normalized,
        ]
    } else if lower.ends_with(".m2") {
        vec![normalized.clone(), format!("{}.mdx", normalized)]
    } else if lower.ends_with(".mdl") {
        vec![
            format!("{}.m2", &normalized[..normalized.len() - 4]),
            normalized,
        ]
    } else {
        vec![normalized]
    }
}

/// Sibling skin path for a model and LOD profile index.
///
/// Legacy external skins use the model stem plus a two-digit profile index and
/// the `.skin` extension, e.g. `HumanMale00.skin`.
#[must_use]
pub fn skin_path_for_model(model_name: &str, profile_index: usize) -> Option<String> {
    let lower = model_name.to_ascii_lowercase();
    if lower.ends_with(".m2") {
        Some(format!(
            "{}{profile_index:02}.skin",
            &model_name[..model_name.len() - 3]
        ))
    } else if lower.ends_with(".mdx") {
        Some(format!(
            "{}{profile_index:02}.skin",
            &model_name[..model_name.len() - 4]
        ))
    } else {
        None
    }
}

/// Model stem for a sibling skin filename (`HumanMale00.skin` -> `HumanMale`).
#[must_use]
pub fn skin_model_stem(skin_name: &str) -> Option<&str> {
    let start = skin_name.len().checked_sub(5)?;
    if !skin_name.get(start..)?.eq_ignore_ascii_case(".skin") {
        return None;
    }
    let stem = &skin_name[..start];
    let split = stem.len().checked_sub(2)?;
    let profile = &stem[split..];
    if !profile.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(&stem[..split])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_model_candidates() {
        assert_eq!(
            model_path_candidates("Character\\Human\\Male\\HumanMale.mdx"),
            vec![
                "Character\\Human\\Male\\HumanMale.m2".to_string(),
                "Character\\Human\\Male\\HumanMale.mdx".to_string(),
            ]
        );
        assert_eq!(
            model_path_candidates("World\\Generic\\CargoNetBoxes.mdl"),
            vec![
                "World\\Generic\\CargoNetBoxes.m2".to_string(),
                "World\\Generic\\CargoNetBoxes.mdl".to_string(),
            ]
        );
    }

    #[test]
    fn parses_skin_names() {
        assert_eq!(
            skin_path_for_model("HumanMale.m2", 0).as_deref(),
            Some("HumanMale00.skin")
        );
        assert_eq!(skin_model_stem("HumanMale00.skin"), Some("HumanMale"));
        assert_eq!(skin_model_stem("Model200.skin"), Some("Model2"));
        assert_eq!(skin_model_stem("Model.skin"), None);
    }
}
