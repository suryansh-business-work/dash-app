//! Is a text one emoji? A reaction is any emoji of the picker, and nothing else: no words, no two at once.

/// Joins two emoji to one, shows the coloured form, and puts a frame around a digit.
const JOINER: char = '\u{200D}';
const COLOURED: char = '\u{FE0F}';
const FRAME: char = '\u{20E3}';

fn is_flag_letter(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

/// Skin tones, and the letters that make the flag of a region.
fn is_modifier(c: char) -> bool {
    matches!(c, COLOURED | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}')
}

fn is_picture(c: char) -> bool {
    matches!(c, '\u{A9}' | '\u{AE}' | '\u{203C}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2190}'..='\u{21FF}'
        | '\u{2300}'..='\u{23FF}' | '\u{24C2}' | '\u{25A0}'..='\u{27BF}' | '\u{2934}'..='\u{2935}' | '\u{2B00}'..='\u{2BFF}'
        | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}' | '\u{1F000}'..='\u{1FAFF}')
}

pub fn is_emoji(text: &str) -> bool {
    let all: Vec<char> = text.chars().collect();
    if all.is_empty() || all.len() > 16 {
        return false;
    }
    if let [digit, rest @ ..] = all.as_slice()
        && matches!(digit, '0'..='9' | '#' | '*')
    {
        return rest == [COLOURED, FRAME];
    }
    if all.iter().any(|c| is_flag_letter(*c)) {
        return all.len() == 2 && all.iter().all(|c| is_flag_letter(*c));
    }
    // A family is several pictures with a joiner between each two.
    text.split(JOINER).all(|part| {
        let mut chars = part.chars();
        chars.next().is_some_and(is_picture) && chars.all(is_modifier)
    })
}

#[cfg(test)]
mod tests {
    use super::is_emoji;

    #[test]
    fn one_emoji_and_nothing_else() {
        for yes in [
            "👍",
            "👍🏽",
            "❤️",
            "🦄",
            "✅",
            "👨‍👩‍👧‍👦",
            "🇮🇳",
            "5️⃣",
            "#️⃣",
            "🏴󠁧󠁢󠁳󠁣󠁴󠁿",
            "❤️‍🔥",
            "™️",
            "㊙️",
        ] {
            assert!(is_emoji(yes), "{yes}");
        }
        for no in [
            "",
            "a",
            "5",
            "👍👍",
            "ok 👍",
            "👍<b>",
            "\u{200D}",
            "🇮",
            "🇮🇳🇮🇳",
            "\u{FE0F}",
            &"👨‍".repeat(20),
        ] {
            assert!(!is_emoji(no), "{no}");
        }
    }
}
