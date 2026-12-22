//! A pull request's diff bytes made readable text (ledger #5208).
//!
//! `gh pr diff` passes a file's content through as it is, so a file with a
//! text-looking name and binary content (encrypted fixtures named `*.json`)
//! puts bytes that are not UTF-8 into the diff, and any file may carry raw
//! control bytes such as ESC. [`readable_diff`] is the one place the PR page,
//! its explanation, its review and the annotation drift check turn those bytes
//! into text:
//!
//! - A diff that is UTF-8 and holds no control character but tab and newline
//!   is returned unchanged, so its text and content hash are exactly what they
//!   were and no annotation drifts.
//! - A file whose hunks are not UTF-8, or hold a NUL, is binary: its header
//!   lines stay, its hunks become one sentence naming it ("Binary content, not
//!   shown: path"), and its path is listed in [`ReadableDiff::withheld`] so a
//!   prompt can say the content was left out.
//! - In every other line, a control character other than tab and newline is
//!   made visible as an escape (`\x1b`, `\r`, `\u{85}`), and a stray byte that
//!   is not UTF-8 as `\xff`. No raw control byte reaches a face.

/// The sentence that stands in for a binary file's hunks; its path follows.
pub(crate) const BINARY_NOT_SHOWN: &str = "Binary content, not shown";

/// A diff as text, with the paths of the files whose content was left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadableDiff {
    pub(crate) text: String,
    pub(crate) withheld: Vec<String>,
}

/// The diff bytes as text every face may show. See the module docs.
pub(crate) fn readable_diff(bytes: &[u8]) -> ReadableDiff {
    if let Ok(text) = std::str::from_utf8(bytes) {
        if !text.chars().any(needs_escape) {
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
            let header = escaped(&section[..hunks]);
            let path = path_of(&header);
            text.push_str(&header);
            if !header.is_empty() && !header.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(BINARY_NOT_SHOWN);
            text.push_str(": ");
            text.push_str(&path);
            text.push('\n');
            withheld.push(path);
        } else {
            text.push_str(&escaped(section));
        }
    }
    ReadableDiff { text, withheld }
}

/// A character no face may carry raw: every control but tab and newline.
fn needs_escape(c: char) -> bool {
    c.is_control() && c != '\t' && c != '\n'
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

/// The bytes as text: UTF-8 runs kept, with each control character but tab
/// and newline escaped, and each byte that is not UTF-8 written `\xNN`.
fn escaped(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if !needs_escape(c) {
                out.push(c);
            } else if c == '\r' {
                out.push_str("\\r");
            } else if (c as u32) < 0x80 {
                out.push_str(&format!("\\x{:02x}", c as u32));
            } else {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
        }
        for b in chunk.invalid() {
            out.push_str(&format!("\\x{b:02x}"));
        }
    }
    out
}

/// The file a section's (escaped) header names: the `+++ b/` path, else the
/// `--- a/` path, else the one in the `diff --git` line; empty when none.
fn path_of(header: &str) -> String {
    let lines = || header.lines();
    if let Some(path) = lines().find_map(|l| l.strip_prefix("+++ b/")) {
        return path.to_string();
    }
    if let Some(path) = lines().find_map(|l| l.strip_prefix("--- a/")) {
        return path.to_string();
    }
    let Some(names) = lines().find_map(|l| l.strip_prefix("diff --git a/")) else {
        return String::new();
    };
    // `a/P b/P`: when both halves name the same path, it is the first half;
    // otherwise (a rename) the new name follows the last ` b/`.
    let half = names.len().saturating_sub(3) / 2;
    if names.len() >= 3
        && names.is_char_boundary(half)
        && names[half..].starts_with(" b/")
        && names[..half] == names[half + 3..]
    {
        return names[..half].to_string();
    }
    match names.rfind(" b/") {
        Some(at) => names[at + 3..].to_string(),
        None => names.to_string(),
    }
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
        for plain in [PLAIN, "", "no trailing newline", "\ttabs\tstay\n"] {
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
            "diff --git a/t.txt b/t.txt\n@@ -1 +1 @@\n-\\x1b[1mbold\\r\n+bell\\x07 del\\x7f c1\\u{85}\tok\n"
        );
        assert!(readable.withheld.is_empty());
        assert!(!readable.text.chars().any(needs_escape));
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
        assert_eq!(path_of("diff --git a/a b c b/a b c\n"), "a b c");
        assert_eq!(path_of("diff --git a/old b/new\n"), "new");
        assert_eq!(path_of("diff --git a/x b/x\n--- a/x\n+++ /dev/null\n"), "x");
        assert_eq!(path_of(""), "");
    }
}
