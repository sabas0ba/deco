//! Choosing the font face from `editor.fontFamily`.
//!
//! The setting is a CSS font-family list, as in VS Code: names separated by
//! commas, each optionally quoted, ending in a generic family such as
//! `monospace`. The default is `monospace` alone. A generic name is not the
//! name of an installed font, so it is mapped to the font system's generic
//! family instead of being looked up literally; looking it up literally
//! falls back to whatever face the system offers first, which is usually
//! proportional, and text then drifts away from the cell grid.

use glyphon::Family;

/// One entry of the list, as the font system understands it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FamilyName {
    /// A font installed under this name.
    Named(String),
    /// `monospace`.
    Monospace,
    /// `serif`.
    Serif,
    /// `sans-serif`.
    SansSerif,
    /// `cursive`.
    Cursive,
    /// `fantasy`.
    Fantasy,
}

impl FamilyName {
    /// The family to give glyphon's text attributes.
    pub fn as_family(&self) -> Family<'_> {
        match self {
            FamilyName::Named(name) => Family::Name(name),
            FamilyName::Monospace => Family::Monospace,
            FamilyName::Serif => Family::Serif,
            FamilyName::SansSerif => Family::SansSerif,
            FamilyName::Cursive => Family::Cursive,
            FamilyName::Fantasy => Family::Fantasy,
        }
    }
}

/// The entries of a font-family list, in order, without quotes. Generic names
/// are recognised without quotes only, as in CSS: `'monospace'` names a font.
pub fn parse(list: &str) -> Vec<FamilyName> {
    list.split(',')
        .filter_map(|entry| {
            let entry = entry.trim();
            let quoted = entry.len() >= 2
                && ((entry.starts_with('\'') && entry.ends_with('\''))
                    || (entry.starts_with('"') && entry.ends_with('"')));
            if quoted {
                let name = entry[1..entry.len() - 1].trim();
                return (!name.is_empty()).then(|| FamilyName::Named(name.to_string()));
            }
            Some(match entry.to_ascii_lowercase().as_str() {
                "" => return None,
                "monospace" => FamilyName::Monospace,
                "serif" => FamilyName::Serif,
                "sans-serif" => FamilyName::SansSerif,
                "cursive" => FamilyName::Cursive,
                "fantasy" => FamilyName::Fantasy,
                _ => FamilyName::Named(entry.to_string()),
            })
        })
        .collect()
}

/// The first entry of `list` that can be used: a generic family, or a named
/// font for which `installed` is true. `monospace` when there is none, since
/// the grid assumes a monospace face.
pub fn choose(list: &str, installed: impl Fn(&str) -> bool) -> FamilyName {
    parse(list)
        .into_iter()
        .find(|family| match family {
            FamilyName::Named(name) => installed(name),
            _ => true,
        })
        .unwrap_or(FamilyName::Monospace)
}

/// Whether `font_system` has a face whose family is `name`, ignoring case as
/// CSS does.
pub fn installed(font_system: &glyphon::FontSystem, name: &str) -> bool {
    font_system.db().faces().any(|face| {
        face.families
            .iter()
            .any(|(family, _)| family.eq_ignore_ascii_case(name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generic_name_is_the_generic_family() {
        assert_eq!(parse("monospace"), [FamilyName::Monospace]);
        assert_eq!(parse(" Sans-Serif "), [FamilyName::SansSerif]);
        assert_eq!(
            parse("'monospace'"),
            [FamilyName::Named("monospace".into())],
            "quoted, it names a font"
        );
    }

    #[test]
    fn the_vs_code_list_is_read_in_order_without_quotes() {
        assert_eq!(
            parse("'Droid Sans Mono', \"Fira Code\", Consolas, monospace"),
            [
                FamilyName::Named("Droid Sans Mono".into()),
                FamilyName::Named("Fira Code".into()),
                FamilyName::Named("Consolas".into()),
                FamilyName::Monospace,
            ]
        );
        assert_eq!(parse(" , ,''"), []);
    }

    #[test]
    fn the_first_installed_font_or_generic_family_is_chosen() {
        let installed = |name: &str| name == "Fira Code";
        assert_eq!(
            choose("'Droid Sans Mono', 'Fira Code', monospace", installed),
            FamilyName::Named("Fira Code".into())
        );
        assert_eq!(
            choose("'Droid Sans Mono', serif", installed),
            FamilyName::Serif
        );
        assert_eq!(
            choose("'Droid Sans Mono'", installed),
            FamilyName::Monospace
        );
        assert_eq!(choose("", installed), FamilyName::Monospace);
    }
}
