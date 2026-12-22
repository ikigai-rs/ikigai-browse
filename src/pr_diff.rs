//! A pull request's diff bytes made readable text (ledger #5208).
//!
//! `gh pr diff` passes a file's content through as it is, so a file with a
//! text-looking name and binary content (encrypted fixtures named `*.json`)
//! puts bytes that are not UTF-8 into the diff, and any file may carry raw
//! control bytes such as ESC. [`readable_diff`] is the one place the PR page,
//! its explanation, its review and the annotation drift check turn those bytes
//! into text:
//!
//! - A diff that is UTF-8 and holds no control character but tab, newline and
//!   a carriage return directly before a newline (a CRLF line ending) is
//!   returned unchanged, byte for byte, so its text and content hash are
//!   exactly what they were and no annotation drifts.
//! - A file whose hunks are not UTF-8, or hold a NUL, is binary: its header
//!   lines stay as git wrote them, its hunks become one sentence naming it
//!   ("Binary content, not shown: path"), and the name is listed in
//!   [`ReadableDiff::withheld`] so a prompt can say the content was left out.
//!   The name is read from the `+++`, `---` or `diff --git` line, in git's
//!   C-quoted form too (`"b/caf\303\251.json"` is `café.json`), and escaped
//!   again so it never holds a raw control character, tab or line break. When
//!   no name can be read, the sentence says so in words.
//! - In every other line, a control character other than tab, newline and a
//!   CRLF line ending's carriage return is made visible as an escape (`\x1b`,
//!   `\r`, `\u{85}`), and a stray byte that is not UTF-8 as `\xff`. No other
//!   raw control byte reaches a face.

/// The sentence that stands in for a binary file's hunks; its path follows.
pub(crate) const BINARY_NOT_SHOWN: &str = "Binary content, not shown";

/// What the sentence and a prompt say in place of a name no header gives.
pub(crate) const UNREADABLE_NAME: &str = "a file whose name could not be read";

/// A diff as text, with the names of the files whose content was left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadableDiff {
    pub(crate) text: String,
    pub(crate) withheld: Vec<String>,
}

/// The diff bytes as text every face may show. See the module docs.
pub(crate) fn readable_diff(bytes: &[u8]) -> ReadableDiff {
    if let Ok(text) = std::str::from_utf8(bytes) {
        if !has_raw_control(text) {
            return ReadableDiff {
                text: text.to_string(),
                withheld: Vec::new(),
            };
        }
    }
    let mut text = String::with_capacity(bytes.len());
    let mut withheld = Vec::new();
    for section in sections(bytes) {
        let hunks = hunks_start(section);
        let body = &section[hunks..];
        if std::str::from_utf8(body).is_err() || body.contains(&0) {
            let header = escaped(&section[..hunks], Keep::Lines);
            let name = path_of(&section[..hunks]).unwrap_or_else(|| UNREADABLE_NAME.to_string());
            text.push_str(&header);
            if !header.is_empty() && !header.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(BINARY_NOT_SHOWN);
            text.push_str(": ");
            text.push_str(&name);
            text.push('\n');
            withheld.push(name);
        } else {
            text.push_str(&escaped(section, Keep::Lines));
        }
    }
    ReadableDiff { text, withheld }
}

/// Whether the text holds a control character a face may not carry raw:
/// any but tab, newline and a carriage return directly before a newline.
fn has_raw_control(text: &str) -> bool {
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' && chars.peek() == Some(&'\n') {
            continue;
        }
        if c.is_control() && c != '\t' && c != '\n' {
            return true;
        }
    }
    false
}

/// Which characters [`escaped`] keeps raw.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// Diff lines: tab, newline and a CRLF line ending's carriage return.
    Lines,
    /// A file name: no control character at all, so it stays on one line.
    Nothing,
}

/// The bytes as text: UTF-8 runs kept, with each control character `keep`
/// does not allow escaped, and each byte that is not UTF-8 written `\xNN`.
fn escaped(bytes: &[u8], keep: Keep) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        let mut chars = chunk.valid().chars().peekable();
        while let Some(c) = chars.next() {
            let kept = !c.is_control()
                || (keep == Keep::Lines
                    && (c == '\t' || c == '\n' || (c == '\r' && chars.peek() == Some(&'\n'))));
            if kept {
                out.push(c);
            } else {
                match c {
                    '\t' => out.push_str("\\t"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    c if (c as u32) < 0x80 => out.push_str(&format!("\\x{:02x}", c as u32)),
                    c => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
                }
            }
        }
        for b in chunk.invalid() {
            out.push_str(&format!("\\x{b:02x}"));
        }
    }
    out
}

/// The diff split before each `diff --git ` line; text before the first one
/// is a section of its own.
fn sections(bytes: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![0];
    let mut at = 0;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if at > 0 && line.starts_with(b"diff --git ") {
            starts.push(at);
        }
        at += line.len();
    }
    starts.push(bytes.len());
    starts.windows(2).map(|w| &bytes[w[0]..w[1]]).collect()
}

/// Where a section's first hunk (`@@` line) begins, or its end.
fn hunks_start(section: &[u8]) -> usize {
    let mut at = 0;
    for line in section.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b"@@") {
            return at;
        }
        at += line.len();
    }
    section.len()
}

/// The name of the file a section's header bytes give, ready to show: the
/// `+++ b/` path, else the `--- a/` path, else the one in the `diff --git`
/// line. A C-quoted path is decoded; the result is escaped with no control
/// character kept raw. `None` when no header line gives a name.
fn path_of(header: &[u8]) -> Option<String> {
    let lines = || {
        header
            .split(|b| *b == b'\n')
            .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
    };
    let named = lines()
        .find_map(|l| side_path(l.strip_prefix(b"+++ ")?, b"b/"))
        .or_else(|| lines().find_map(|l| side_path(l.strip_prefix(b"--- ")?, b"a/")))
        .or_else(|| lines().find_map(|l| git_line_path(l.strip_prefix(b"diff --git ")?)))?;
    Some(escaped(&named, Keep::Nothing))
}

/// The path on a `---` or `+++` line after its marker: quoted or bare, with
/// git's one trailing tab (written after a name holding a space) removed and
/// `prefix` stripped. `/dev/null` names nothing.
fn side_path(rest: &[u8], prefix: &[u8]) -> Option<Vec<u8>> {
    let name = if rest.first() == Some(&b'"') {
        unquote(rest)?.0
    } else {
        rest.strip_suffix(b"\t").unwrap_or(rest).to_vec()
    };
    name.strip_prefix(prefix).map(<[u8]>::to_vec)
}

/// The new path on a `diff --git` line after its marker: `a/P b/P`, either
/// half possibly C-quoted.
fn git_line_path(rest: &[u8]) -> Option<Vec<u8>> {
    if rest.first() == Some(&b'"') {
        let (_, tail) = unquote(rest)?;
        let b = tail.strip_prefix(b" ")?;
        return side_path(b, b"b/");
    }
    // A bare old name and a quoted new one: `a/old "b/caf\303\251"`.
    for at in 0..rest.len() {
        if rest[at..].starts_with(b" \"b/") {
            if let Some((name, tail)) = unquote(&rest[at + 1..]) {
                if tail.is_empty() {
                    return name.strip_prefix(b"b/").map(<[u8]>::to_vec);
                }
            }
        }
    }
    let names = rest.strip_prefix(b"a/")?;
    // `a/P b/P`: when both halves name the same path, it is the first half;
    // otherwise (a rename) the new name follows the last ` b/`.
    if names.len() >= 3 {
        let half = (names.len() - 3) / 2;
        if names[half..].starts_with(b" b/") && names[..half] == names[half + 3..] {
            return Some(names[..half].to_vec());
        }
    }
    match names.windows(3).rposition(|w| w == b" b/") {
        Some(at) => Some(names[at + 3..].to_vec()),
        None => Some(names.to_vec()),
    }
}

/// A C-quoted string at the start of `s` (git's `quote_c_style`): its bytes
/// decoded, and what follows the closing quote. `None` when it is malformed.
fn unquote(s: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let mut out = Vec::new();
    let mut i = 1;
    if s.first() != Some(&b'"') {
        return None;
    }
    while i < s.len() {
        match s[i] {
            b'"' => return Some((out, &s[i + 1..])),
            b'\\' => {
                let e = *s.get(i + 1)?;
                i += 2;
                out.push(match e {
                    b'a' => 0x07,
                    b'b' => 0x08,
                    b't' => b'\t',
                    b'n' => b'\n',
                    b'v' => 0x0b,
                    b'f' => 0x0c,
                    b'r' => b'\r',
                    b'"' | b'\\' => e,
                    b'0'..=b'3' => {
                        let digits = s.get(i..i + 2)?;
                        if !digits.iter().all(|d| (b'0'..=b'7').contains(d)) {
                            return None;
                        }
                        i += 2;
                        ((e - b'0') << 6) | ((digits[0] - b'0') << 3) | (digits[1] - b'0')
                    }
                    _ => return None,
                });
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::content_hash;

    const PLAIN: &str = "diff --git a/src/lib.rs b/src/lib.rs\n\
         --- a/src/lib.rs\n\
         +++ b/src/lib.rs\n\
         @@ -1,3 +1,4 @@\n \
         fn alpha() {}\n\
         +fn beta() {}\n \
         fn gamma() {}\n";

    const BINARY: &[u8] = b"diff --git a/fixtures/secret.json b/fixtures/secret.json\n\
          new file mode 100644\n\
          --- /dev/null\n\
          +++ b/fixtures/secret.json\n\
          @@ -0,0 +1 @@\n\
          +\xff\xfe\x1b[31m\x9c\xc3(\n";

    /// Point 5: a diff without such bytes keeps exactly its text and hash, so
    /// an annotation made before the fix does not drift.
    #[test]
    fn a_plain_diff_keeps_its_text_and_content_hash() {
        let crlf = PLAIN.replace('\n', "\r\n");
        for plain in [
            PLAIN,
            "",
            "no trailing newline",
            "\ttabs\tstay\n",
            crlf.as_str(),
            "+ends in CRLF\r\n+last line has none",
        ] {
            let readable = readable_diff(plain.as_bytes());
            assert_eq!(readable.text, plain);
            assert!(readable.withheld.is_empty());
            assert_eq!(
                content_hash(readable.text.as_bytes()),
                content_hash(plain.as_bytes())
            );
        }
    }

    /// Point 2: the binary file is its header and one sentence; the ordinary
    /// file's diff is unchanged around it, wherever it sits.
    #[test]
    fn a_binary_file_is_named_and_its_content_left_out() {
        let mut bytes = BINARY.to_vec();
        bytes.extend_from_slice(PLAIN.as_bytes());
        let readable = readable_diff(&bytes);
        assert_eq!(
            readable.text,
            format!(
                "diff --git a/fixtures/secret.json b/fixtures/secret.json\n\
                 new file mode 100644\n\
                 --- /dev/null\n\
                 +++ b/fixtures/secret.json\n\
                 Binary content, not shown: fixtures/secret.json\n{PLAIN}"
            )
        );
        assert_eq!(readable.withheld, vec!["fixtures/secret.json".to_string()]);
    }

    /// A NUL in valid UTF-8 is binary too, as git itself judges it.
    #[test]
    fn a_nul_byte_marks_a_file_binary() {
        let bytes = b"diff --git a/x.bin b/x.bin\n@@ -1 +1 @@\n-a\0b\n+c\n";
        let readable = readable_diff(bytes);
        assert_eq!(
            readable.text,
            "diff --git a/x.bin b/x.bin\nBinary content, not shown: x.bin\n"
        );
        assert_eq!(readable.withheld, vec!["x.bin".to_string()]);
    }

    /// Point 3: a text file holding ESC, CR or another control still shows its
    /// diff, each such character made visible.
    #[test]
    fn control_characters_in_a_text_file_are_made_visible() {
        let bytes = "diff --git a/t.txt b/t.txt\n@@ -1 +1 @@\n-\x1b[1mbold\r\n+bell\x07 del\x7f c1\u{85}\tok\n";
        let readable = readable_diff(bytes.as_bytes());
        assert_eq!(
            readable.text,
            "diff --git a/t.txt b/t.txt\n@@ -1 +1 @@\n-\\x1b[1mbold\r\n+bell\\x07 del\\x7f c1\\u{85}\tok\n"
        );
        assert!(readable.withheld.is_empty());
        assert!(!has_raw_control(&readable.text));
    }

    /// Rework point 5: a carriage return before a newline is a line ending
    /// and stays; anywhere else it is made visible as `\r`.
    #[test]
    fn a_carriage_return_is_kept_only_as_a_line_ending() {
        let bytes = "diff --git a/w.txt b/w.txt\n@@ -1 +1 @@\n-over\rwrite\r\n+\x1b ok\r\n+lone\r";
        let readable = readable_diff(bytes.as_bytes());
        assert_eq!(
            readable.text,
            "diff --git a/w.txt b/w.txt\n@@ -1 +1 @@\n-over\\rwrite\r\n+\\x1b ok\r\n+lone\\r"
        );
        // A CR before a stray byte is not a line ending either.
        let readable = readable_diff(b"diff --git a/x b/x\n@@ -0,0 +1 @@\n+a\r\xff\n");
        assert!(readable.text.ends_with("Binary content, not shown: x\n"));
        assert_eq!(escaped(b"a\r\xff\r\n", Keep::Lines), "a\\r\\xff\r\n");
    }

    /// A header whose path is not UTF-8 shows the stray byte escaped, never
    /// raw and never as a replacement character.
    #[test]
    fn a_path_that_is_not_utf8_is_escaped() {
        let bytes = b"diff --git a/caf\xe9 b/caf\xe9\n@@ -1 +1 @@\n-a\n+\xff\n";
        let readable = readable_diff(bytes);
        assert_eq!(
            readable.text,
            "diff --git a/caf\\xe9 b/caf\\xe9\nBinary content, not shown: caf\\xe9\n"
        );
        assert!(!readable.text.contains('\u{fffd}'));
    }

    #[test]
    fn the_path_comes_from_the_header() {
        let path = |h: &str| path_of(h.as_bytes());
        assert_eq!(path("diff --git a/a b c b/a b c\n").unwrap(), "a b c");
        assert_eq!(path("diff --git a/old b/new\n").unwrap(), "new");
        assert_eq!(
            path("diff --git a/x b/x\n--- a/x\n+++ /dev/null\n").unwrap(),
            "x"
        );
        assert_eq!(path(""), None);
        assert_eq!(path("garbage\n"), None);
    }

    /// A binary file's diff with the given header lines and one hunk.
    fn binary_with(header: &str) -> Vec<u8> {
        let mut bytes = header.as_bytes().to_vec();
        bytes.extend_from_slice(b"@@ -0,0 +1 @@\n+\xff\xfe\x00\n");
        bytes
    }

    /// Rework point 1: git C-quotes a path holding a non-ASCII character. A
    /// new, a changed and a deleted binary file are each named decoded, and
    /// their header lines stay as git wrote them.
    #[test]
    fn a_quoted_non_ascii_path_is_decoded() {
        for header in [
            "diff --git \"a/caf\\303\\251.json\" \"b/caf\\303\\251.json\"\n\
             new file mode 100644\n--- /dev/null\n+++ \"b/caf\\303\\251.json\"\n",
            "diff --git \"a/caf\\303\\251.json\" \"b/caf\\303\\251.json\"\n\
             index 1111111..2222222 100644\n--- \"a/caf\\303\\251.json\"\n+++ \"b/caf\\303\\251.json\"\n",
            "diff --git \"a/caf\\303\\251.json\" \"b/caf\\303\\251.json\"\n\
             deleted file mode 100644\n--- \"a/caf\\303\\251.json\"\n+++ /dev/null\n",
            // No ---/+++ lines: the name comes from the diff --git line.
            "diff --git \"a/caf\\303\\251.json\" \"b/caf\\303\\251.json\"\n",
            "diff --git a/old.json \"b/caf\\303\\251.json\"\n",
        ] {
            let readable = readable_diff(&binary_with(header));
            assert_eq!(
                readable.text,
                format!("{header}Binary content, not shown: café.json\n")
            );
            assert_eq!(readable.withheld, vec!["café.json".to_string()]);
        }
    }

    /// Rework points 1 and 4: `\"` and `\\` decode; a quoted `\n` or `\t`
    /// is escaped again, so the name stays on one line.
    #[test]
    fn a_quoted_path_with_escapes_stays_on_one_line() {
        let cases = [
            (r#"say \"hi\".json"#, r#"say "hi".json"#),
            (r"back\\slash.json", r"back\slash.json"),
            (r"two\nlines.json", r"two\nlines.json"),
            (r"tab\there\033.json", r"tab\there\x1b.json"),
            (r"odd\377.json", r"odd\xff.json"),
        ];
        for (quoted, shown) in cases {
            let header = format!(
                "diff --git \"a/{quoted}\" \"b/{quoted}\"\nnew file mode 100644\n\
                 --- /dev/null\n+++ \"b/{quoted}\"\n"
            );
            let readable = readable_diff(&binary_with(&header));
            let sentence = format!("Binary content, not shown: {shown}\n");
            assert!(readable.text.ends_with(&sentence), "{}", readable.text);
            assert_eq!(readable.withheld, vec![shown.to_string()]);
            assert!(!readable.withheld[0].chars().any(char::is_control));
            assert!(!has_raw_control(&readable.text));
        }
    }

    /// Rework point 2: git writes one tab after a name holding a space on the
    /// `---` and `+++` lines; it is not part of the name.
    #[test]
    fn the_tab_after_a_path_with_a_space_is_dropped() {
        let header = "diff --git a/with space.txt b/with space.txt\n\
                      index 1111111..2222222 100644\n\
                      --- a/with space.txt\t\n+++ b/with space.txt\t\n";
        let readable = readable_diff(&binary_with(header));
        assert_eq!(readable.withheld, vec!["with space.txt".to_string()]);
        assert_eq!(
            readable.text,
            format!("{header}Binary content, not shown: with space.txt\n")
        );
        // The --- line alone (a deleted file) loses its tab too.
        let header = "diff --git a/with space.txt b/with space.txt\n\
                      --- a/with space.txt\t\n+++ /dev/null\n";
        assert_eq!(
            readable_diff(&binary_with(header)).withheld,
            vec!["with space.txt".to_string()]
        );
    }

    /// Rework point 3: a header that gives no name says so in words.
    #[test]
    fn a_file_whose_name_cannot_be_read_is_said_so() {
        for header in [
            "",
            "diff --git \"a/broken\n",
            "diff --git \"a/x\\q\" \"b/x\\q\"\n",
        ] {
            let mut bytes = binary_with(header);
            bytes.extend_from_slice(PLAIN.as_bytes());
            let readable = readable_diff(&bytes);
            assert_eq!(
                readable.text,
                format!(
                    "{header}Binary content, not shown: a file whose name could not be read\n{PLAIN}"
                ),
                "{header:?}: {}",
                readable.text
            );
            assert_eq!(readable.withheld, vec![UNREADABLE_NAME.to_string()]);
        }
    }
}
