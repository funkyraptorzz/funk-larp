//! What the menu says, in the player's language. The texts are Fidelity's (`larp_core::i18n`, `locales/*.json`); where they have none, or say something
//! else than is true here, it is ours in English.
use larp_core::i18n;
use larp_game::settings::Setting;

/// The text of this key, or ours where there is none.
pub(super) fn say(key: &str, ours: &'static str) -> &'static str {
    i18n::lookup(key).unwrap_or(ours)
}

/// The same for a text of an option: only where the English one of the key is ours, for then the others say the same. (Some of the options here are
/// among those that Fidelity has beside its settings.)
fn same(key: &str, what: &str, ours: &'static str) -> &'static str {
    let keys = [format!("setting.{key}.{what}"), format!("look.start.{key}.{what}"), format!("look.{}.{what}", key.trim_start_matches("menu_"))];
    keys.iter().find(|key| i18n::english(key) == Some(ours)).map_or(ours, |key| say(key, ours))
}

pub(super) fn label(of: &Setting) -> &'static str {
    same(of.key, "label", of.label)
}

pub(super) fn about(of: &Setting) -> &'static str {
    same(of.key, "about", of.about)
}

/// A value as it is shown. (In the file it is always English.)
pub(super) fn value(of: &Setting, text: &str) -> String {
    if of.key == "language" {
        return i18n::language_name(text).unwrap_or(text).to_owned();
    }
    let word = text.to_ascii_lowercase().replace([' ', '-'], "_").replace("extra_large", "xlarge");
    // (What is no word has no key: a size, a number, a letter.)
    let named = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // (After the first two they are of one kind of option each; the English ones are ours already.)
    let of = if i18n::language() == "en" { &VALUES[..2] } else { &VALUES[..] };
    let known = if word.bytes().all(named) { of.iter().find_map(|of| i18n::lookup(&format!("{of}.{word}"))) } else { None };
    known.unwrap_or(text).to_owned()
}

/// What the keys of values begin with.
const VALUES: [&str; 7] = ["menu.choice", "look.display", "look.intensity", "look.lightbar", "look.corner", "look.color", "look.text"];

/// How many letters of the usual width a text is about as wide as.
pub(super) fn wide(text: &str) -> f32 {
    i18n::display_width(text) as f32
}

/// Whose letters of Windows' the language is written in.
pub(super) fn letters() -> &'static str {
    match i18n::language() {
        "zh-CN" => "Microsoft YaHei UI",
        "zh-TW" => "Microsoft JhengHei UI",
        _ => "Segoe UI",
    }
}
