//! Split one program line into address words.

/// One address word, for example X-1.5 or G01.
#[derive(Clone, Debug)]
pub struct Word {
    /// Upper-case address letter.
    pub letter: char,
    pub value: f64,
    /// The word as written (letter plus number), for messages.
    pub text: String,
}

/// The result of one line.
#[derive(Debug, Default)]
pub struct Line {
    /// Words in line order. N words are dropped.
    pub words: Vec<Word>,
    /// (rule ID, message) pairs for GC001 and GC003.
    pub errors: Vec<(&'static str, String)>,
    /// Unsupported features (GC090 kinds) found on this line.
    pub unsupported: Vec<&'static str>,
}

/// A longer line is GC001.
pub const MAX_LINE: usize = 256;

/// Address letters that this tool reads.
const LETTERS: &str = "DFGHIJKMNPQRSTXYZ";

/// Read one raw program line.
pub fn lex_line(raw: &str) -> Line {
    let mut out = Line::default();
    if raw.chars().count() > MAX_LINE {
        out.errors
            .push(("GC001", format!("line is longer than {MAX_LINE} characters")));
        return out;
    }

    // Remove ( ... ) comments (no nesting) and all text after ';'.
    let mut text = String::new();
    let mut in_comment = false;
    for c in raw.chars() {
        if in_comment {
            if c == ')' {
                in_comment = false;
            }
        } else if c == '(' {
            in_comment = true;
        } else if c == ';' {
            break;
        } else {
            text.push(c);
        }
    }
    if in_comment {
        out.errors.push(("GC001", "comment is not closed".to_string()));
        return out;
    }

    let trimmed = text.trim();
    if trimmed.starts_with('%') {
        return out;
    }
    // Block delete '/': the switch is assumed off, so the line runs.
    let body = trimmed.strip_prefix('/').unwrap_or(trimmed);
    if body.contains('#') {
        out.unsupported.push("macro variable (#)");
        return out;
    }

    // Spaces are allowed between and inside words.
    let chars: Vec<char> = body.chars().filter(|c| !c.is_whitespace()).collect();
    let mut i = 0;
    while i < chars.len() {
        let letter = chars[i].to_ascii_uppercase();
        if !LETTERS.contains(letter) {
            if letter == 'O' && out.words.is_empty() {
                out.unsupported.push("O-word program number or O-call");
                return out;
            }
            let msg = if letter.is_ascii_alphabetic() {
                format!("address letter {letter} is not supported")
            } else {
                let rest: String = chars[i..].iter().collect();
                format!("text '{rest}' is not a word")
            };
            out.errors.push(("GC001", msg));
            return out;
        }
        i += 1;
        let start = i;
        if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
            i += 1;
        }
        let mut digits = 0;
        let mut dots = 0;
        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
            if chars[i] == '.' {
                dots += 1;
            } else {
                digits += 1;
            }
            i += 1;
        }
        let num: String = chars[start..i].iter().collect();
        let value = match num.parse::<f64>() {
            Ok(v) if digits > 0 && dots < 2 => v,
            _ => {
                out.errors
                    .push(("GC001", format!("bad number '{num}' after {letter}")));
                return out;
            }
        };
        if letter != 'N' {
            out.words.push(Word {
                letter,
                value,
                text: format!("{letter}{num}"),
            });
        }
    }

    if let Some(msg) = find_duplicate(&out.words) {
        out.errors.push(("GC003", msg));
    }
    out
}

/// Find two words of one letter, or two G/M codes of one modal group.
fn find_duplicate(words: &[Word]) -> Option<String> {
    for (a, wa) in words.iter().enumerate() {
        for wb in &words[a + 1..] {
            if wa.letter != wb.letter {
                continue;
            }
            if wa.letter == 'G' || wa.letter == 'M' {
                let ga = modal_group(wa.letter, wa.value);
                let gb = modal_group(wb.letter, wb.value);
                if ga.is_some() && ga == gb {
                    return Some(format!(
                        "{} and {} are in the same modal group",
                        wa.text, wb.text
                    ));
                }
            } else {
                return Some(format!("two {} words on one line", wa.letter));
            }
        }
    }
    None
}

/// Return the code number of a G or M word when it is a whole number.
pub fn code_number(value: f64) -> Option<i64> {
    if (0.0..1000.0).contains(&value) && value.fract() == 0.0 {
        Some(value as i64)
    } else {
        None
    }
}

/// Modal group of a G or M code (after NIST RS274NGC). M groups start at 100.
pub fn modal_group(letter: char, value: f64) -> Option<i64> {
    let code = code_number(value)?;
    let group = if letter == 'G' {
        match code {
            4 => 0,
            0..=3 | 80..=83 => 1,
            17..=19 => 2,
            90..=91 => 3,
            93..=95 => 5,
            20..=21 => 6,
            40..=42 => 7,
            43 | 49 => 8,
            54..=59 => 12,
            _ => return None,
        }
    } else {
        match code {
            0..=2 | 30 => 104,
            6 => 106,
            3..=5 => 107,
            7..=9 => 108,
            98..=99 => 110,
            _ => return None,
        }
    };
    Some(group)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(line: &Line) -> String {
        line.words.iter().map(|w| w.letter).collect()
    }

    #[test]
    fn words_are_read() {
        let l = lex_line("G1 X-1.5 Y2 F100");
        assert!(l.errors.is_empty());
        assert_eq!(letters(&l), "GXYF");
        assert_eq!(l.words[1].value, -1.5);
        assert_eq!(l.words[3].value, 100.0);
    }

    #[test]
    fn comments_in_both_forms_are_removed() {
        let l = lex_line("G0 (move to start) X1 ; rest of line Y9");
        assert!(l.errors.is_empty());
        assert_eq!(letters(&l), "GX");
    }

    #[test]
    fn unclosed_comment_is_gc001() {
        let l = lex_line("G0 (no end X1");
        assert_eq!(l.errors[0].0, "GC001");
        assert!(l.words.is_empty());
    }

    #[test]
    fn block_delete_line_is_read() {
        let l = lex_line("/G0 X1");
        assert!(l.errors.is_empty());
        assert_eq!(letters(&l), "GX");
    }

    #[test]
    fn n_numbers_are_dropped() {
        let l = lex_line("N10 G1 X1");
        assert!(l.errors.is_empty());
        assert_eq!(letters(&l), "GX");
    }

    #[test]
    fn lower_case_is_accepted() {
        let l = lex_line("g1 x2.5 f300");
        assert!(l.errors.is_empty());
        assert_eq!(letters(&l), "GXF");
        assert_eq!(l.words[1].value, 2.5);
    }

    #[test]
    fn leading_dot_and_leading_zero() {
        let l = lex_line("G01 X.5 Y-.25");
        assert!(l.errors.is_empty());
        assert_eq!(l.words[0].value, 1.0);
        assert_eq!(l.words[0].text, "G01");
        assert_eq!(l.words[1].value, 0.5);
        assert_eq!(l.words[2].value, -0.25);
    }

    #[test]
    fn duplicates_are_gc003() {
        assert_eq!(lex_line("X1 X2").errors[0].0, "GC003");
        assert_eq!(lex_line("G0 G1 X1").errors[0].0, "GC003");
        assert_eq!(lex_line("M3 M5").errors[0].0, "GC003");
        // Different modal groups on one line are allowed.
        assert!(lex_line("G0 G90 G21 M3 M8").errors.is_empty());
    }

    #[test]
    fn bad_text_and_long_line_are_gc001() {
        assert_eq!(lex_line("G0 X1 @").errors[0].0, "GC001");
        assert_eq!(lex_line("G0 X").errors[0].0, "GC001");
        assert_eq!(lex_line("A10").errors[0].0, "GC001");
        let long = format!("G0 X1 ({})", "C".repeat(300));
        assert_eq!(lex_line(&long).errors[0].0, "GC001");
    }

    #[test]
    fn macros_and_o_words_are_unsupported_not_errors() {
        let l = lex_line("#100 = 5");
        assert!(l.errors.is_empty());
        assert_eq!(l.unsupported.len(), 1);
        let o = lex_line("O100 (DEMO)");
        assert!(o.errors.is_empty());
        assert_eq!(o.unsupported.len(), 1);
        assert!(lex_line("%").words.is_empty());
    }
}
