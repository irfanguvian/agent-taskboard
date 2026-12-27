use std::io::{Error, ErrorKind, Read};

use crate::pages::{clean_title, decode_entities};

const CHUNK_BYTES: usize = 64 * 1024;
const MOST_WORD_BYTES: usize = 4 * 1024 * 1024;
const MOST_SCRIPT_BYTES: usize = 256 * 1024;
const MOST_NAME_LETTERS: usize = 32;
const TITLE: &str = "title";
const SCRIPT: &str = "script";
const DRAWING: &str = "svg";
const LINK: &str = "a";
const LINK_ADDRESS: &str = "href";
const WORD_ATTRIBUTES: [&str; 6] = [
    "alt",
    "aria-label",
    "placeholder",
    "srcdoc",
    "title",
    "value",
];
const TAGS_INSIDE_A_LINE: [&str; 30] = [
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
    "kbd", "mark", "q", "s", "samp", "script", "small", "span", "strong", "style", "sub", "sup",
    "time", "u", "var", "wbr",
];
const TAGS_WITH_A_SPACE: [&str; 10] = [
    "button", "img", "input", "label", "option", "select", "svg", "td", "th", "tspan",
];

#[derive(Default)]
pub(crate) struct PageWords {
    pub(crate) title: Option<String>,
    pub(crate) text: String,
    pub(crate) scripts: String,
}

#[derive(Clone, Copy, Default, PartialEq, PartialOrd)]
enum Gap {
    #[default]
    None,
    Space,
    Line,
}

#[derive(Clone, Copy, Default)]
enum Value {
    #[default]
    None,
    Expected,
    Bare,
    Quoted(u8),
}

#[derive(Default)]
struct Tag {
    name: String,
    has_whole_name: bool,
    is_end: bool,
    ends_with_slash: bool,
    attribute: String,
    has_whole_attribute: bool,
    value: Value,
    is_kept: bool,
    kept: Vec<u8>,
    words: Vec<u8>,
    link: Vec<u8>,
}

#[derive(Default)]
enum Place {
    #[default]
    Text,
    AfterLess,
    AfterBang,
    AfterDash,
    Comment {
        dashes: u8,
        has_bang: bool,
    },
    InTag(Tag),
    Hidden {
        name: String,
        matched: usize,
    },
}

#[derive(Default)]
struct Reader {
    place: Place,
    gap: Gap,
    drawings: usize,
    text: Vec<u8>,
    link: Vec<u8>,
    hidden: Vec<u8>,
    title: Option<Vec<u8>>,
    scripts: Vec<u8>,
}

fn starts_tag(name: String, is_end: bool) -> Place {
    Place::InTag(Tag {
        name,
        is_end,
        ..Tag::default()
    })
}

fn gap_of(name: &str) -> Gap {
    if TAGS_INSIDE_A_LINE.contains(&name) {
        Gap::None
    } else if TAGS_WITH_A_SPACE.contains(&name) {
        Gap::Space
    } else {
        Gap::Line
    }
}

fn is_end_letter(name: &str, place: usize, byte: u8) -> bool {
    match place {
        0 => byte == b'<',
        1 => byte == b'/',
        _ => name.as_bytes().get(place - 2) == Some(&byte.to_ascii_lowercase()),
    }
}

fn add_letter(name: &mut String, byte: u8) {
    if name.len() < MOST_NAME_LETTERS {
        name.push(byte.to_ascii_lowercase() as char);
    }
}

fn not_whole(reason: &str) -> Error {
    Error::new(ErrorKind::InvalidData, reason)
}

impl Tag {
    fn read(&mut self, byte: u8) -> bool {
        let is_space = byte.is_ascii_whitespace();
        match self.value {
            Value::Quoted(quote) if byte == quote => self.end_value(),
            Value::Quoted(_) if self.is_kept => self.kept.push(byte),
            Value::Quoted(_) => {}
            _ if byte == b'>' => {
                self.end_value();
                return true;
            }
            Value::Expected if is_space => {}
            Value::Expected if matches!(byte, b'"' | b'\'') => self.value = Value::Quoted(byte),
            Value::Bare if is_space => self.end_value(),
            Value::Expected | Value::Bare => {
                self.value = Value::Bare;
                if self.is_kept {
                    self.kept.push(byte);
                }
            }
            Value::None => self.read_name(byte),
        }
        false
    }

    fn read_name(&mut self, byte: u8) {
        let is_space = byte.is_ascii_whitespace();
        if !is_space {
            self.ends_with_slash = byte == b'/';
        }
        let is_between = is_space || byte == b'/';
        if !self.has_whole_name {
            self.has_whole_name = is_between;
            if !is_between {
                add_letter(&mut self.name, byte);
            }
        } else if byte == b'=' && !self.attribute.is_empty() {
            self.value = Value::Expected;
            self.is_kept = self.is_wanted();
        } else if is_between {
            self.has_whole_attribute = true;
        } else {
            if std::mem::take(&mut self.has_whole_attribute) {
                self.attribute.clear();
            }
            add_letter(&mut self.attribute, byte);
        }
    }

    fn is_wanted(&self) -> bool {
        let name = self.attribute.as_str();
        let is_word = WORD_ATTRIBUTES.contains(&name) || name.starts_with("data-");
        !self.is_end && (is_word || (name == LINK_ADDRESS && self.name == LINK))
    }

    fn end_value(&mut self) {
        let value = std::mem::take(&mut self.kept);
        let is_web_address = value.starts_with(b"http://") || value.starts_with(b"https://");
        let is_data = self.attribute.starts_with("data-");
        if self.attribute == LINK_ADDRESS {
            if is_web_address {
                self.link = value;
            }
        } else if !value.is_empty() && (!is_data || value.contains(&b' ')) {
            self.words.extend(value);
            self.words.push(b' ');
        }
        self.attribute.clear();
        self.has_whole_attribute = false;
        self.value = Value::None;
    }
}

impl Reader {
    fn widen(&mut self, gap: Gap) {
        if gap > self.gap {
            self.gap = gap;
        }
    }

    fn push(&mut self, byte: u8) {
        if byte.is_ascii_whitespace() || byte.is_ascii_control() {
            return self.widen(Gap::Space);
        }
        match std::mem::take(&mut self.gap) {
            _ if self.text.is_empty() => {}
            Gap::None => {}
            Gap::Space => self.text.push(b' '),
            Gap::Line => self.text.push(b'\n'),
        }
        self.text.push(byte);
    }

    fn push_all(&mut self, words: &[u8]) {
        for byte in words {
            self.push(*byte);
        }
    }

    fn push_link(&mut self) {
        let link = std::mem::take(&mut self.link);
        if !link.is_empty() && !self.text.ends_with(&link) {
            self.push_all(b" (");
            self.push_all(&link);
            self.push(b')');
        }
    }

    fn end_tag(&mut self, tag: Tag) -> Place {
        self.widen(gap_of(&tag.name));
        if tag.name == LINK {
            self.push_link();
            self.link = tag.link;
        }
        if !tag.words.is_empty() {
            self.widen(Gap::Space);
            self.push_all(&tag.words);
        }
        if tag.name == DRAWING {
            if tag.is_end {
                self.drawings = self.drawings.saturating_sub(1);
            } else if !tag.ends_with_slash {
                self.drawings += 1;
            }
        }
        let is_in_drawing = self.drawings > 0;
        let is_hidden = match tag.name.as_str() {
            TITLE => !is_in_drawing,
            SCRIPT | "style" => !(is_in_drawing && tag.ends_with_slash),
            _ => false,
        };
        if tag.is_end || !is_hidden {
            return Place::Text;
        }
        Place::Hidden {
            name: tag.name,
            matched: 0,
        }
    }

    fn end_hidden(&mut self, name: &str) {
        let mut hidden = std::mem::take(&mut self.hidden);
        if name == TITLE && self.title.is_none() {
            self.title = Some(hidden);
        } else if name == SCRIPT && !hidden.trim_ascii().is_empty() {
            if !self.scripts.is_empty() {
                self.scripts.extend(b"\n\n");
            }
            self.scripts.append(&mut hidden);
        }
    }

    fn read_hidden(&mut self, name: String, matched: usize, byte: u8) -> Place {
        let end_letters = name.len() + 2;
        if matched == end_letters && (byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>')) {
            self.hidden
                .truncate(self.hidden.len().saturating_sub(end_letters));
            self.end_hidden(&name);
            self.place = starts_tag(name, true);
            self.read(byte);
            return std::mem::take(&mut self.place);
        }
        if name == TITLE || name == SCRIPT {
            self.hidden.push(byte);
        }
        let matched = if matched < end_letters && is_end_letter(&name, matched, byte) {
            matched + 1
        } else {
            usize::from(byte == b'<')
        };
        Place::Hidden { name, matched }
    }

    fn read(&mut self, byte: u8) {
        if let Place::InTag(tag) = &mut self.place {
            if tag.read(byte) {
                let tag = std::mem::take(tag);
                self.place = self.end_tag(tag);
            }
            return;
        }
        let place = std::mem::take(&mut self.place);
        self.place = match (place, byte) {
            (Place::Text, b'<') => Place::AfterLess,
            (Place::Text, _) => {
                self.push(byte);
                Place::Text
            }
            (Place::AfterLess, b'!') => Place::AfterBang,
            (Place::AfterLess, b'/' | b'?') => starts_tag(String::new(), true),
            (Place::AfterLess, _) if byte.is_ascii_alphabetic() => {
                starts_tag(char::from(byte.to_ascii_lowercase()).to_string(), false)
            }
            (Place::AfterLess, _) => {
                self.push(b'<');
                return self.read(byte);
            }
            (Place::AfterBang, b'-') => Place::AfterDash,
            (Place::AfterDash, b'-') => Place::Comment {
                dashes: 2,
                has_bang: false,
            },
            (Place::AfterBang | Place::AfterDash, _) => {
                self.place = starts_tag(String::new(), true);
                return self.read(byte);
            }
            (Place::Comment { dashes: 2.., .. } | Place::Comment { has_bang: true, .. }, b'>') => {
                Place::Text
            }
            (Place::Comment { dashes, .. }, _) => Place::Comment {
                dashes: if byte == b'-' {
                    dashes.saturating_add(1)
                } else {
                    0
                },
                has_bang: byte == b'!' && dashes >= 2,
            },
            (Place::InTag(tag), _) => Place::InTag(tag),
            (Place::Hidden { name, matched }, _) => self.read_hidden(name, matched, byte),
        };
    }

    fn is_too_big(&self) -> bool {
        self.hidden.len() > MOST_SCRIPT_BYTES
            || self.text.len() + self.scripts.len() > MOST_WORD_BYTES
    }

    fn words(mut self) -> PageWords {
        self.push_link();
        let decoded = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\u{a0}', " ");
        PageWords {
            title: self
                .title
                .as_deref()
                .and_then(|title| clean_title(&decoded(title))),
            text: decode_entities(&decoded(&self.text)).trim().to_string(),
            scripts: decoded(&self.scripts).trim().to_string(),
        }
    }
}

pub(crate) fn read_page_words(mut page: impl Read) -> std::io::Result<PageWords> {
    let mut reader = Reader::default();
    let mut chunk = vec![0; CHUNK_BYTES];
    loop {
        let length = match page.read(&mut chunk) {
            Ok(0) if matches!(reader.place, Place::Text) => return Ok(reader.words()),
            Ok(0) => return Err(not_whole("a part of the page never ends")),
            Ok(length) => length,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        for byte in &chunk[..length] {
            reader.read(*byte);
        }
        if reader.is_too_big() {
            return Err(not_whole("the page has too many words"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::read_page_words;

    struct OneByOne<'a>(&'a [u8]);

    impl std::io::Read for OneByOne<'_> {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let Some((first, rest)) = self.0.split_first() else {
                return Ok(0);
            };
            into[0] = *first;
            self.0 = rest;
            Ok(1)
        }
    }

    fn text_of(html: &str) -> String {
        read_page_words(OneByOne(html.as_bytes())).unwrap().text
    }

    #[test]
    fn x1_only_the_words_of_a_page_are_read() {
        for (html, text) in [
            ("<p>One</p><p>T<b>w</b>o</p>", "One\nTwo"),
            ("<td>a</td><td>b</td>", "a b"),
            ("a < b && c > d", "a < b && c > d"),
            ("<p title='a > b' data-x=\"</p>\">c", "a > b c"),
            ("<p>don't</p><p>can't</p>", "don't\ncan't"),
            ("<!DOCTYPE html><!-- a > b -- c --><!-->x", "x"),
            ("a<!-- b ! > --! c --!>d", "ad"),
            ("<script>if (a </b) '</scripts>'</SCRIPT >x", "x"),
            ("<style>a</style><svg/>x<svg/>y", "x y"),
            (
                "x<svg aria-label=Steps><title>All</title><text>Step<tspan>1</tspan></text><style/></svg>y",
                "x Steps\nAll\nStep 1\ny",
            ),
            (
                "<img src=\"data:image/png;base64,AA A\" alt = 'Fast &amp; slow'><input value=8080 placeholder>",
                "Fast & slow 8080",
            ),
            (
                "See <a class=x href=\"https://x.dev/?a=1&amp;b=2\">the change</a>, <a href='#top'>top</a>.",
                "See the change (https://x.dev/?a=1&b=2), top.",
            ),
            (
                "<a href=https://x.dev>https://x.dev</a> <a href=\"http://y.dev\">y",
                "https://x.dev y (http://y.dev)",
            ),
            (
                "<button data-answer=\"Yes, build it\" data-id=\"b1\" class=\"a b\">Yes</button value=no>",
                "Yes, build it Yes",
            ),
            ("é&#233; &lt;b&gt; &amp;lt;", "éé <b> &lt;"),
            ("&ldquo;a&rdquo; &rarr; b&hellip; &nope;", "“a” → b… &nope;"),
        ] {
            assert_eq!(text_of(html), text, "{html}");
        }
    }

    #[test]
    fn x1_the_first_title_is_the_title() {
        let html = "<head><title>A </titles> &amp;\n b</title></head><title>c</title><p>d";
        let words = read_page_words(OneByOne(html.as_bytes())).unwrap();
        assert_eq!(words.title.as_deref(), Some("A </titles> & b"));
        assert_eq!(words.text, "d");
    }

    #[test]
    fn x1_the_scripts_of_a_page_are_kept_letter_by_letter() {
        let html = "<script>\n if (a < b) say('&amp; </p>');</script >Costs<script src=\"x.js\"></script><script type=\"application/json\">{\"rows\": [\"Oracle\"]}</script>";
        let words = read_page_words(OneByOne(html.as_bytes())).unwrap();
        assert_eq!(words.text, "Costs");
        assert_eq!(
            words.scripts,
            "if (a < b) say('&amp; </p>');\n\n{\"rows\": [\"Oracle\"]}"
        );
    }

    #[test]
    fn x2_a_page_that_cannot_be_read_to_its_end_is_an_error() {
        let long_words = "a".repeat(super::MOST_WORD_BYTES + 1);
        let long_script = format!(
            "<script>{}</script>",
            "a".repeat(super::MOST_SCRIPT_BYTES + super::CHUNK_BYTES)
        );
        for html in [
            "a<script>never closed",
            "a<!-- never closed",
            "a<p title=\"never closed",
            &long_words,
            &long_script,
        ] {
            let error = read_page_words(html.as_bytes()).err().unwrap();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        }
    }
}
