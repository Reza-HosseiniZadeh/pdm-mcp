//! Input rules for links, file names and video quality, plus the URL redaction
//! used on everything that goes back to the agent.

use crate::error::{Error, Result};
use crate::host;

pub const MAX_URL_BYTES: usize = 8 * 1024;
/// Measured in UTF-16 code units, the way the daemon counts. The daemon cuts
/// names at 240 units, and cutting a name that ends in a long extension can
/// expose an inner one, so names are kept well below that.
const MAX_FILENAME_UNITS: usize = 200;
/// The daemon's own limit; it cuts anything longer, so such a link leaf is refused.
const DAEMON_FILENAME_UNITS: usize = 240;
const MAX_SITE_TEXT_CHARS: usize = 200;

/// Extensions that run code when opened. A file name that ends in one is
/// refused instead of being rewritten, so the agent learns why.
const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe",
    "msi",
    "bat",
    "cmd",
    "ps1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "scr",
    "lnk",
    "com",
    "pif",
    "hta",
    "jar",
    "reg",
    "dll",
    "cpl",
    "msp",
    "scf",
    "url",
    "inf",
    "msc",
    "appx",
    "msix",
    "appinstaller",
    "application",
    "appref-ms",
    "chm",
    "wsc",
    "sct",
    "diagcab",
    "settingcontent-ms",
    "library-ms",
    "searchconnector-ms",
    "psm1",
    "xll",
    "jnlp",
    "pyw",
    "msixbundle",
    "appxbundle",
];

const RESERVED_STEMS: &[&str] = &[
    "con",
    "prn",
    "aux",
    "nul",
    "conin$",
    "conout$",
    "com1",
    "com2",
    "com3",
    "com4",
    "com5",
    "com6",
    "com7",
    "com8",
    "com9",
    "com\u{b9}",
    "com\u{b2}",
    "com\u{b3}",
    "lpt1",
    "lpt2",
    "lpt3",
    "lpt4",
    "lpt5",
    "lpt6",
    "lpt7",
    "lpt8",
    "lpt9",
    "lpt\u{b9}",
    "lpt\u{b2}",
    "lpt\u{b3}",
];

/// Checks a download link: http or https only, no credentials, no whitespace,
/// and a host that is not this computer or a private network. Returns the link
/// in the one form used from then on: a link without a path gets a `/` after
/// the host, because the daemon would otherwise take the host name for the
/// file name.
pub fn validate_url(url: &str) -> Result<String> {
    if url.is_empty() {
        return Err(Error::invalid("url is empty"));
    }
    if url.len() > MAX_URL_BYTES {
        return Err(Error::invalid("url is longer than 8 KiB"));
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(Error::invalid(
            "url contains whitespace or control characters",
        ));
    }
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| Error::invalid("url must start with http:// or https://"))?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(Error::invalid("only http and https links are supported"));
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.contains('@') {
        return Err(Error::invalid(
            "url must not contain a user name or password",
        ));
    }
    if authority.is_empty() || authority.starts_with(':') {
        return Err(Error::invalid("url has no host"));
    }
    host::check_authority(authority)?;
    if rest[authority_end..].starts_with('/') {
        Ok(url.to_string())
    } else {
        let at = scheme.len() + "://".len() + authority_end;
        Ok(format!("{}/{}", &url[..at], &url[at..]))
    }
}

/// Refuses a link whose last path segment names an executable or script, the
/// way the daemon will name the file: query and fragment dropped, the segment
/// percent-decoded, invisible characters removed. A name longer than the
/// daemon accepts is refused too, since the daemon would cut it. Used where
/// nobody looks at the name before the download starts, on the link returned
/// by `validate_url`; the caller decides what a refusal leads to.
pub fn refuse_executable_link(url: &str) -> Result<()> {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    let after_scheme = without_query
        .split_once("://")
        .map_or(without_query, |(_, rest)| rest);
    let path = after_scheme.split_once('/').map_or("", |(_, path)| path);
    let segment = path.rsplit(['/', '\\']).next().unwrap_or("");
    let leaf = strip_invisible(&percent_decode_utf8(segment));
    if utf16_len(&leaf) > DAEMON_FILENAME_UNITS {
        return Err(Error::Refused(format!(
            "This link ends in a file name too long to check. {ASK_THE_USER}"
        )));
    }
    match blocked_extension(&leaf) {
        Some(ext) => Err(Error::Refused(format!(
            "This link ends in a .{ext} file name. {ASK_THE_USER}"
        ))),
        None => Ok(()),
    }
}

const ASK_THE_USER: &str = "Ask the user to add it from the PDM window, where they see the \
                            name, instead of using auto-confirm.";

/// Decodes `%XX` escapes as UTF-8, the way the daemon does when it names a
/// file from a link. Text that does not decode cleanly is left as it is.
fn percent_decode_utf8(input: &str) -> String {
    if !input.contains('%') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

/// A string that came from a website or from the daemon's records of one:
/// control characters dropped and the length capped, so it can be returned to
/// the agent as plain data.
pub fn site_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_SITE_TEXT_CHARS)
        .collect()
}

/// `site_text` for a JSON value; anything but a string becomes `null`.
pub fn site_value(value: &serde_json::Value) -> serde_json::Value {
    value
        .as_str()
        .map_or(serde_json::Value::Null, |t| site_text(t).into())
}

/// Scheme, host and path of a link; the query, fragment and any credentials
/// are dropped because they often carry tokens.
pub fn redact_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return String::from("<invalid url>");
    };
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (authority, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let mut out = format!("{}://{}{}", scheme.to_ascii_lowercase(), host, path);
    if out.chars().count() > 200 {
        out = out.chars().take(200).collect();
        out.push('…');
    }
    out
}

/// Cleans a file name suggested by the agent. Path separators and other
/// characters Windows forbids become `_`; names that would run code are
/// rejected. The daemon applies its own rules afterwards.
pub fn filename(input: &str) -> Result<String> {
    let mut name = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => name.push('_'),
            c if c.is_control() || is_removed_format_char(c) => {}
            c => name.push(c),
        }
    }
    let name = collapse_dots(&name);
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() {
        return Err(Error::invalid("filename has no usable characters"));
    }

    // Shortening keeps only an extension of 16 units or less, so a longer one
    // (`.settingcontent-ms`) would be cut off instead of being refused.
    if let Some(ext) = blocked_extension(name) {
        return Err(Error::invalid(format!(
            "files ending in .{ext} are not allowed"
        )));
    }
    let name = shorten(name);
    if let Some(ext) = blocked_extension(&name) {
        return Err(Error::invalid(format!(
            "files ending in .{ext} are not allowed"
        )));
    }
    Ok(neutralize_reserved(name))
}

/// The blocked extension a file name ends in, if any. Trailing dots and
/// spaces are ignored because Windows ignores them too.
fn blocked_extension(name: &str) -> Option<String> {
    let name = name.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let ext = extension(name)?;
    BLOCKED_EXTENSIONS.contains(&ext.as_str()).then_some(ext)
}

fn strip_invisible(name: &str) -> String {
    name.chars()
        .filter(|&c| !c.is_control() && !is_removed_format_char(c))
        .collect()
}

/// Invisible format characters that the daemon removes from every file name,
/// so a name that ends in `.exe` once they are gone is an executable. The
/// list is the daemon's own; zero-width (non-)joiners are not in it because
/// Persian words need them.
fn is_removed_format_char(c: char) -> bool {
    matches!(c as u32,
        0x00AD
        | 0x0600..=0x0605
        | 0x061C
        | 0x06DD
        | 0x070F
        | 0x08E2
        | 0x180E
        | 0x200B
        | 0x200E..=0x200F
        | 0x2028..=0x202E
        | 0x2060..=0x2064
        | 0x2066..=0x206F
        | 0xFEFF
        | 0xFFF9..=0xFFFB
        | 0x110BD
        | 0x110CD
        | 0x13430..=0x1343F
        | 0x1BCA0..=0x1BCA3
        | 0x1D173..=0x1D17A
        | 0xE0001
        | 0xE0020..=0xE007F)
}

fn collapse_dots(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut previous_dot = false;
    for c in name.chars() {
        if c == '.' && previous_dot {
            continue;
        }
        previous_dot = c == '.';
        out.push(c);
    }
    out
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The longest prefix of `text` that fits in `max` UTF-16 code units, never
/// splitting a character.
fn take_units(text: &str, max: usize) -> &str {
    let mut used = 0;
    for (i, c) in text.char_indices() {
        used += c.len_utf16();
        if used > max {
            return &text[..i];
        }
    }
    text
}

/// Cuts the stem so the whole name fits, keeping a short extension intact.
fn shorten(name: &str) -> String {
    if utf16_len(name) <= MAX_FILENAME_UNITS {
        return name.to_string();
    }
    match name.rfind('.') {
        Some(dot) if utf16_len(&name[dot..]) <= 16 => {
            let ext = &name[dot..];
            let keep = MAX_FILENAME_UNITS - utf16_len(ext);
            let stem = take_units(&name[..dot], keep);
            format!("{}{ext}", stem.trim_end_matches(['.', ' ']))
        }
        _ => take_units(name, MAX_FILENAME_UNITS).to_string(),
    }
}

fn extension(name: &str) -> Option<String> {
    let (_, ext) = name.rsplit_once('.')?;
    Some(ext.trim().to_lowercase())
}

fn neutralize_reserved(name: String) -> String {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_lowercase();
    if RESERVED_STEMS.contains(&stem.as_str()) {
        format!("_{name}")
    } else {
        name
    }
}

/// How good a video the user wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Best,
    Audio,
    Height(u32),
}

const H264: &str = "[vcodec~='^(avc|h264)']";

impl Quality {
    pub fn parse(value: &serde_json::Value) -> Result<Quality> {
        match value {
            serde_json::Value::String(s) if s == "best" => Ok(Quality::Best),
            serde_json::Value::String(s) if s == "audio" => Ok(Quality::Audio),
            serde_json::Value::Number(n) => match n.as_u64() {
                Some(h @ 144..=4320) => Ok(Quality::Height(h as u32)),
                _ => Err(Error::invalid(
                    "quality height must be between 144 and 4320",
                )),
            },
            _ => Err(Error::invalid(
                "quality must be \"best\", \"audio\" or a height such as 720",
            )),
        }
    }

    /// The yt-dlp format selector. Built here from the three allowed shapes;
    /// text from the agent never reaches yt-dlp.
    pub fn selector(self) -> String {
        match self {
            Quality::Best => "bv*+ba/b".to_string(),
            Quality::Audio => "mp3:ba/b".to_string(),
            Quality::Height(h) => {
                let base = format!("bv*[height<={h}]+ba/b[height<={h}]/b");
                if h <= 1080 {
                    format!("bv*[height<={h}]{H264}+ba[ext=m4a]/{base}")
                } else {
                    base
                }
            }
        }
    }

    pub fn label(self) -> String {
        match self {
            Quality::Best => "Best available".to_string(),
            Quality::Audio => "Audio only (MP3)".to_string(),
            Quality::Height(h) => format!("{h}p"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rejected(url: &str) -> bool {
        validate_url(url).is_err()
    }

    #[test]
    fn accepts_plain_http_and_https_links() {
        for url in [
            "http://example.com/a.zip",
            "https://example.com/dl?token=abc&v=2#frag",
            "HTTPS://Example.com:8443/x",
            "https://[2606:4700::1111]:8080/file",
        ] {
            assert!(validate_url(url).is_ok(), "{url}");
        }
    }

    #[test]
    fn rejects_other_schemes_and_malformed_links() {
        for url in [
            "",
            "javascript:alert(1)",
            "file:///c:/windows/win.ini",
            "ftp://example.com/a",
            "data:text/html,hi",
            "example.com/a.zip",
            "http://",
            "http:///path",
            "https://:443/a",
            "https://exa mple.com/",
            "https://example.com/\n",
            "https://example.com/a\u{0}b",
        ] {
            assert!(rejected(url), "{url:?}");
        }
    }

    #[test]
    fn rejects_credentials_in_any_position_of_the_authority() {
        assert!(rejected("https://user:pw@example.com/a"));
        assert!(rejected("https://user@example.com/a"));
        assert!(rejected("https://@example.com/"));
        // An @ in the path or query is ordinary data.
        assert!(validate_url("https://example.com/@user/a").is_ok());
        assert!(validate_url("https://example.com/a?mail=x@y").is_ok());
    }

    #[test]
    fn rejects_links_to_this_computer_and_private_networks() {
        for url in [
            "http://10.1.2.3/a",
            "http://192.168.0.1:8080/a",
            "https://printer.local/a",
            "https://[fe80::1]/a",
            "http://nas/a",
            "http://2852039166/a",
        ] {
            assert!(rejected(url), "{url}");
        }
    }

    #[test]
    fn url_length_limit_is_8_kib() {
        let ok = format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES - 20));
        assert!(validate_url(&ok).is_ok());
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES));
        assert!(rejected(&long));
    }

    #[test]
    fn redaction_drops_query_fragment_and_credentials() {
        assert_eq!(
            redact_url("https://cdn.example.com/f/a.zip?sig=SECRET&exp=1#x"),
            "https://cdn.example.com/f/a.zip"
        );
        assert_eq!(
            redact_url("https://user:pw@example.com/a?x=1"),
            "https://example.com/a"
        );
        assert_eq!(redact_url("HTTP://Example.com"), "http://Example.com");
        assert_eq!(redact_url("not a url"), "<invalid url>");
        assert!(redact_url(&format!("https://e.com/{}", "a".repeat(500))).ends_with('…'));
    }

    #[test]
    fn filename_keeps_ordinary_names() {
        assert_eq!(filename("report 2026.pdf").unwrap(), "report 2026.pdf");
        assert_eq!(
            filename("فایل\u{200c}نمونه.zip").unwrap(),
            "فایل\u{200c}نمونه.zip"
        );
        assert_eq!(filename("archive.tar.gz").unwrap(), "archive.tar.gz");
    }

    #[test]
    fn filename_turns_path_tricks_into_a_plain_leaf() {
        for name in [
            "../../evil.txt",
            "..\\..\\evil.txt",
            "/etc/passwd",
            "C:\\Windows\\win.ini",
            "a/../b.txt",
        ] {
            let out = filename(name).unwrap();
            assert!(!out.contains(['/', '\\', ':']), "{out}");
            assert!(!out.contains(".."), "{out}");
        }
        assert_eq!(filename("../../evil.txt").unwrap(), "_._evil.txt");
    }

    #[test]
    fn filename_rejects_executables_and_scripts() {
        for name in [
            "setup.exe",
            "A.EXE",
            "x.msi",
            "x.bat",
            "x.cmd",
            "x.ps1",
            "x.vbs",
            "x.js",
            "x.scr",
            "x.lnk",
            "x.com",
            "x.pif",
            "x.hta",
            "x.jar",
            "x.reg",
            "x.application",
            "x.appref-ms",
            "x.chm",
            "x.wsc",
            "x.sct",
            "x.diagcab",
            "x.settingcontent-ms",
            "x.library-ms",
            "x.searchconnector-ms",
            "x.psm1",
            "x.xll",
            "x.jnlp",
            "x.pyw",
            "x.msixbundle",
            "x.appxbundle",
            "X.SettingContent-MS",
            "movie.mp4.exe",
            "trail.exe.",
            "trail.exe ",
            "x.exe\u{202e}",
            "x.e\u{200b}xe",
        ] {
            assert!(filename(name).is_err(), "{name:?}");
        }
        // Having the word in the stem or as a longer extension is fine.
        assert!(filename("exe.txt").is_ok());
        assert!(filename("x.exe2").is_ok());
    }

    #[test]
    fn disk_images_and_python_scripts_are_still_accepted() {
        for name in [
            "ubuntu.iso",
            "backup.img",
            "disk.vhd",
            "disk.vhdx",
            "tool.py",
        ] {
            assert_eq!(filename(name).unwrap(), name);
        }
    }

    #[test]
    fn long_names_with_a_blocked_extension_are_refused_not_cut() {
        // Every blocked extension, after names of lengths around the cap and
        // well past it. The two longest extensions do not fit the 16 units
        // that `shorten` keeps, so only the check before shortening sees them.
        for ext in BLOCKED_EXTENSIONS {
            for stem in [150, 183, 190, 199, 200, 300, 500] {
                let name = format!("{}.{ext}", "a".repeat(stem));
                assert!(filename(&name).is_err(), ".{ext} after {stem}");
            }
        }
        let long_ext = format!("{}.settingcontent-ms", "a".repeat(190));
        assert!(utf16_len(&long_ext) > MAX_FILENAME_UNITS);
        assert!(filename(&long_ext).is_err());
        // Names that merely resemble them are still cut and accepted.
        let near = format!("{}.settingcontent", "a".repeat(300));
        assert!(utf16_len(&filename(&near).unwrap()) <= MAX_FILENAME_UNITS);
    }

    #[test]
    fn links_ending_in_the_new_extensions_are_refused() {
        for ext in [
            "application",
            "settingcontent-ms",
            "searchconnector-ms",
            "xll",
        ] {
            assert!(
                refuse_executable_link(&format!("https://h.test/x.{ext}")).is_err(),
                "{ext}"
            );
        }
        assert!(refuse_executable_link("https://h.test/disk.iso").is_ok());
        assert!(refuse_executable_link("https://h.test/tool.py").is_ok());
    }

    /// The code points the daemon removes from every file name, written out
    /// separately from the implementation (first, last).
    const DAEMON_REMOVED: &[(u32, u32)] = &[
        (0x00AD, 0x00AD),
        (0x0600, 0x0605),
        (0x061C, 0x061C),
        (0x06DD, 0x06DD),
        (0x070F, 0x070F),
        (0x08E2, 0x08E2),
        (0x180E, 0x180E),
        (0x200B, 0x200B),
        (0x200E, 0x200F),
        (0x2028, 0x202E),
        (0x2060, 0x2064),
        (0x2066, 0x206F),
        (0xFEFF, 0xFEFF),
        (0xFFF9, 0xFFFB),
        (0x110BD, 0x110BD),
        (0x110CD, 0x110CD),
        (0x13430, 0x1343F),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        (0xE0001, 0xE0001),
        (0xE0020, 0xE007F),
    ];

    #[test]
    fn the_removed_characters_are_exactly_the_daemons() {
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            let listed = DAEMON_REMOVED
                .iter()
                .any(|&(a, b)| (a..=b).contains(&(c as u32)));
            // Control characters are removed for a different reason.
            if !c.is_control() {
                assert_eq!(is_removed_format_char(c), listed, "U+{:04X}", c as u32);
            }
        }
    }

    #[test]
    fn no_invisible_character_hides_an_executable_extension() {
        for ext in BLOCKED_EXTENSIONS {
            for &(first, last) in DAEMON_REMOVED {
                for cp in first..=last {
                    let c = char::from_u32(cp).unwrap();
                    let plain = format!("name.{ext}");
                    // Inserted at every position, including both ends.
                    for at in 0..=plain.len() {
                        let mut name = plain.clone();
                        name.insert(at, c);
                        assert!(filename(&name).is_err(), "{name:?} (U+{cp:04X})");
                        let url = format!("https://h.test/dl/{name}");
                        assert!(refuse_executable_link(&url).is_err(), "{url:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn persian_joiners_do_not_count_as_invisible() {
        // They stay in the name, so the extension is a different one.
        for c in ['\u{200c}', '\u{200d}'] {
            let name = format!("a.e{c}xe");
            assert_eq!(filename(&name).unwrap(), name);
        }
    }

    #[test]
    fn a_link_is_judged_by_the_name_the_daemon_will_give_the_file() {
        for url in [
            "https://h.test/setup.exe",
            "https://h.test/a/b/SETUP.EXE?x=1#y",
            "https://h.test/se%74up.exe",
            "https://h.test/setup%2eexe",
            "https://h.test/x%5Csetup.msi",
            "https://h.test/setup.exe%20",
            "https://h.test/%D9%81.exe",
            "http://h.test:8080/dir/run.PS1",
        ] {
            assert!(refuse_executable_link(url).is_err(), "{url}");
        }
        for url in [
            "https://h.test/",
            "https://h.test",
            "https://h.test/setup.exe/",
            "https://h.test/file.zip?name=setup.exe",
            "https://h.test/file.zip#setup.exe",
            "https://h.test/exe",
            "https://h.test/a.exe2",
            "https://h.test/%FF%FE.bin",
        ] {
            assert!(refuse_executable_link(url).is_ok(), "{url}");
        }
    }

    #[test]
    fn site_text_loses_controls_and_is_capped() {
        assert_eq!(site_text("a\nb\u{7}c"), "abc");
        assert_eq!(site_text(&"x".repeat(300)).chars().count(), 200);
        assert_eq!(site_text(&"ب".repeat(300)).chars().count(), 200);
        assert_eq!(site_value(&json!(5)), serde_json::Value::Null);
        assert_eq!(site_value(&json!("t")), json!("t"));
    }

    #[test]
    fn filename_neutralizes_reserved_device_names() {
        assert_eq!(filename("con").unwrap(), "_con");
        assert_eq!(filename("NUL.txt").unwrap(), "_NUL.txt");
        assert_eq!(filename("com1.log").unwrap(), "_com1.log");
        assert_eq!(filename("LPT9").unwrap(), "_LPT9");
        assert_eq!(filename("conin$").unwrap(), "_conin$");
        assert_eq!(filename("console.txt").unwrap(), "console.txt");
    }

    #[test]
    fn filename_trims_dots_spaces_and_controls() {
        assert_eq!(filename("  name.txt. . ").unwrap(), "name.txt");
        assert_eq!(filename("na\u{1}me\u{7f}.txt").unwrap(), "name.txt");
        assert_eq!(filename("a:b.txt").unwrap(), "a_b.txt");
        assert_eq!(filename("C:evil.txt").unwrap(), "C_evil.txt");
        assert_eq!(filename("a<b>|c?.txt").unwrap(), "a_b__c_.txt");
    }

    #[test]
    fn filename_rejects_names_with_nothing_left() {
        for name in ["", " ", ".", "..", "...", "\u{202e}", "\u{1}\u{2}"] {
            assert!(filename(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn filename_strips_invisible_direction_marks() {
        assert_eq!(filename("inv\u{202e}txt.pdf").unwrap(), "invtxt.pdf");
    }

    #[test]
    fn filename_is_capped_and_keeps_a_short_extension() {
        let long = format!("{}.pdf", "a".repeat(500));
        let out = filename(&long).unwrap();
        assert_eq!(utf16_len(&out), MAX_FILENAME_UNITS);
        assert!(out.ends_with(".pdf"));
        let no_ext = "b".repeat(500);
        assert_eq!(
            filename(&no_ext).unwrap().chars().count(),
            MAX_FILENAME_UNITS
        );
        let multibyte = "ب".repeat(300);
        assert_eq!(
            filename(&multibyte).unwrap().chars().count(),
            MAX_FILENAME_UNITS
        );
    }

    #[test]
    fn quality_accepts_only_the_three_shapes() {
        assert_eq!(Quality::parse(&json!("best")).unwrap(), Quality::Best);
        assert_eq!(Quality::parse(&json!("audio")).unwrap(), Quality::Audio);
        assert_eq!(Quality::parse(&json!(720)).unwrap(), Quality::Height(720));
        assert_eq!(Quality::parse(&json!(144)).unwrap(), Quality::Height(144));
        assert_eq!(Quality::parse(&json!(4320)).unwrap(), Quality::Height(4320));
        for bad in [
            json!(143),
            json!(4321),
            json!(-1),
            json!(720.5),
            json!("720"),
            json!("BEST"),
            json!("bv*+ba/b"),
            json!("best; --exec calc"),
            json!(null),
            json!(true),
            json!([720]),
        ] {
            assert!(Quality::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn selectors_are_built_from_the_shape_only() {
        assert_eq!(Quality::Best.selector(), "bv*+ba/b");
        assert_eq!(Quality::Audio.selector(), "mp3:ba/b");
        let hd = Quality::Height(1080).selector();
        assert!(hd.starts_with("bv*[height<=1080][vcodec~='^(avc|h264)']+ba[ext=m4a]/"));
        assert!(hd.ends_with("/b[height<=1080]/b"));
        assert_eq!(
            Quality::Height(2160).selector(),
            "bv*[height<=2160]+ba/b[height<=2160]/b"
        );
        assert_eq!(Quality::Height(720).label(), "720p");
    }

    #[test]
    fn filename_is_measured_in_utf16_units_like_the_daemon() {
        // 118 astral characters are 236 units: past the daemon's 240 once the
        // rest is added, although only 140 characters long.
        let name = format!("{}.exe.{}", "\u{1f600}".repeat(118), "b".repeat(17));
        let out = filename(&name).unwrap();
        assert!(utf16_len(&out) <= MAX_FILENAME_UNITS, "{}", utf16_len(&out));
        assert!(!out.contains("exe"));
        // A name of exactly 200 units is left alone.
        let fits = "\u{1f600}".repeat(100);
        assert_eq!(filename(&fits).unwrap(), fits);
    }

    #[test]
    fn a_cut_that_lands_after_an_inner_extension_is_refused() {
        // Cutting the whole name (the last extension is too long to keep)
        // would leave `.exe` at the end.
        let astral = format!("{}.exe.{}", "\u{1f600}".repeat(98), "b".repeat(17));
        assert!(filename(&astral).is_err());
        let ascii = format!("{}.exe.{}", "a".repeat(196), "b".repeat(17));
        assert!(filename(&ascii).is_err());
    }

    #[test]
    fn a_link_leaf_longer_than_the_daemon_accepts_is_refused() {
        let leaf = format!("{}.exe.{}", "a".repeat(236), "b".repeat(17));
        let err = refuse_executable_link(&format!("https://h.test/{leaf}")).unwrap_err();
        assert!(err.to_string().contains("Ask the user"), "{err}");
        // Counted in UTF-16 units: 121 astral characters are 242.
        let astral = "\u{1f600}".repeat(121);
        assert!(refuse_executable_link(&format!("https://h.test/{astral}")).is_err());
        // The limit itself still passes.
        let at_limit = "a".repeat(DAEMON_FILENAME_UNITS);
        assert!(refuse_executable_link(&format!("https://h.test/{at_limit}")).is_ok());
        let over = "a".repeat(DAEMON_FILENAME_UNITS + 1);
        assert!(refuse_executable_link(&format!("https://h.test/{over}")).is_err());
        // Invisible characters do not count towards the length.
        let padded = format!(
            "{}{}",
            "a".repeat(DAEMON_FILENAME_UNITS),
            "\u{ad}".repeat(50)
        );
        assert!(refuse_executable_link(&format!("https://h.test/{padded}")).is_ok());
    }

    #[test]
    fn a_link_without_a_path_gets_one_in_the_canonical_form() {
        for (given, canonical) in [
            ("https://evil.com", "https://evil.com/"),
            ("https://evil.com?x=1", "https://evil.com/?x=1"),
            ("https://evil.com#y", "https://evil.com/#y"),
            ("https://evil.com?x=1#y", "https://evil.com/?x=1#y"),
            ("http://evil.com:8080", "http://evil.com:8080/"),
            ("https://[2606:4700::1111]", "https://[2606:4700::1111]/"),
            ("https://evil.com/", "https://evil.com/"),
            ("https://evil.com/?x", "https://evil.com/?x"),
            ("https://evil.com/a.zip", "https://evil.com/a.zip"),
        ] {
            assert_eq!(validate_url(given).unwrap(), canonical, "{given}");
        }
    }

    #[test]
    fn the_executable_check_sees_the_canonical_link() {
        let canonical = validate_url("https://evil.com?x=a.exe#b.exe").unwrap();
        assert_eq!(canonical, "https://evil.com/?x=a.exe#b.exe");
        assert!(refuse_executable_link(&canonical).is_ok());
        // With the path in place, the host is never the leaf.
        let canonical = validate_url("https://setup.exe").unwrap();
        assert!(refuse_executable_link(&canonical).is_ok());
    }
}
