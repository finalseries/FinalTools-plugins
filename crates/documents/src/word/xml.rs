//! Elements of a part of a Word file, kept so that what is not understood is written back as it was read.

use std::fmt::Write;

/// Deeper than any real document. One that is made to be deeper would end the program.
const DEEPEST: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct El {
    pub name: String,
    /// The values as they are in the file, with `&amp;` and its like.
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    El(El),
    /// Text, a comment or anything else between tags, as it is in the file.
    Raw(String),
}

impl El {
    pub fn new(name: &str) -> El {
        El {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn with(mut self, name: &str, value: &str) -> El {
        self.set(name, value);
        self
    }

    pub fn child(mut self, kid: El) -> El {
        self.kids.push(Node::El(kid));
        self
    }

    /// An attribute as it is meant.
    pub fn attr(&self, name: &str) -> Option<String> {
        let found = self.attrs.iter().find(|a| a.0 == name)?;
        Some(plain(&found.1))
    }

    pub fn number(&self, name: &str) -> Option<i32> {
        let text = self.attr(name)?;
        // Some programs write `240.5`.
        let value = text.trim().parse::<f64>().ok()?;
        Some(value.clamp(-1e8, 1e8) as i32)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        let value = escape(value);
        match self.attrs.iter_mut().find(|a| a.0 == name) {
            Some(a) => a.1 = value,
            None => self.attrs.push((name.into(), value)),
        }
    }

    pub fn unset(&mut self, name: &str) {
        self.attrs.retain(|a| a.0 != name);
    }

    pub fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| match k {
            Node::El(e) => Some(e),
            Node::Raw(_) => None,
        })
    }

    pub fn find(&self, name: &str) -> Option<&El> {
        self.els().find(|e| e.name == name)
    }

    /// The `w:val` of a child.
    pub fn val(&self, name: &str) -> Option<String> {
        self.find(name)?.attr("w:val")
    }

    /// Whether a property such as `<w:b/>` is on, off or not said.
    pub fn on(&self, name: &str) -> Option<bool> {
        let e = self.find(name)?;
        let off = matches!(e.attr("w:val").as_deref(), Some("0" | "false" | "off"));
        Some(!off)
    }

    pub fn remove(&mut self, name: &str) {
        self.kids
            .retain(|k| !matches!(k, Node::El(e) if e.name == name));
    }

    /// Puts a property where Word's schema wants it: before the first that comes after it in `order`.
    pub fn put(&mut self, kid: El, order: &[&str]) {
        let place = |name: &str| order.iter().position(|o| *o == name);
        if let Some(Node::El(old)) = self
            .kids
            .iter_mut()
            .find(|k| matches!(k, Node::El(e) if e.name == kid.name))
        {
            *old = kid;
            return;
        }
        let own = place(&kid.name).unwrap_or(order.len());
        let at = self
            .kids
            .iter()
            .position(|k| matches!(k, Node::El(e) if place(&e.name).unwrap_or(order.len()) > own));
        let at = at.unwrap_or(self.kids.len());
        self.kids.insert(at, Node::El(kid));
    }

    /// The first element of this name anywhere below.
    pub fn deep(&self, name: &str) -> Option<&El> {
        self.els().find_map(|e| {
            if e.name == name {
                Some(e)
            } else {
                e.deep(name)
            }
        })
    }

    /// The text directly inside.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for kid in &self.kids {
            if let Node::Raw(raw) = kid {
                words(raw, &mut out);
            }
        }
        out
    }

    /// The words of all elements of these names below, with a space after each paragraph.
    pub fn all_text(&self, names: &[&str], out: &mut String) {
        for e in self.els() {
            if names.contains(&&*e.name) {
                out.push_str(&e.text());
            } else {
                e.all_text(names, out);
                if matches!(&*e.name, "w:p" | "a:p") {
                    out.push(' ');
                }
            }
        }
    }

    pub fn write(&self, out: &mut String) {
        self.open(out, self.kids.is_empty());
        if self.kids.is_empty() {
            return;
        }
        for kid in &self.kids {
            match kid {
                Node::El(e) => e.write(out),
                Node::Raw(raw) => out.push_str(raw),
            }
        }
        self.close(out);
    }

    /// The tag it begins with.
    pub fn open(&self, out: &mut String, empty: bool) {
        let _ = write!(out, "<{}", self.name);
        for (name, value) in &self.attrs {
            let _ = write!(out, " {name}=\"{value}\"");
        }
        out.push_str(if empty { "/>" } else { ">" });
    }

    pub fn close(&self, out: &mut String) {
        let _ = write!(out, "</{}>", self.name);
    }

    pub fn xml(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }
}

/// The words of what stands between tags. A comment has none.
fn words(raw: &str, out: &mut String) {
    let mut rest = raw;
    while let Some(at) = rest.find('<') {
        out.push_str(&plain(&rest[..at]));
        let special = &rest[at..];
        if let Some(data) = special.strip_prefix("<![CDATA[") {
            let end = data.find("]]>").unwrap_or(data.len());
            out.push_str(&data[..end]);
        }
        rest = &special[special_end(special).unwrap_or(special.len())..];
    }
    out.push_str(&plain(rest));
}

pub fn plain(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.into();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // A name is short, and a number may have any zeros before it.
        let named = |b: &u8| b.is_ascii_alphanumeric() || *b == b'#';
        let len = rest.bytes().skip(1).take_while(|b| named(b)).count() + 1;
        let end = rest[len..].starts_with(';').then_some(len);
        let name = end.map(|e| &rest[1..e]);
        let c = name.and_then(|name| match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => {
                let code = name.strip_prefix('#')?;
                let code = match code.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => code.parse(),
                };
                char::from_u32(code.ok()?)
            }
        });
        match (c, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    escape_into(text, &mut out);
    out
}

pub(crate) fn escape_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Not allowed in XML at all: Word would not open the file.
            c if c < ' ' && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

/// The length of a comment, an instruction or CDATA that `rest` begins with.
fn special_end(rest: &str) -> Option<usize> {
    for (begin, end) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")] {
        if let Some(rest) = rest.strip_prefix(begin) {
            return Some(begin.len() + rest.find(end)? + end.len());
        }
    }
    None
}

/// Reads one tag that `text` has at `at`. Gives the element without its children, where the tag ends, and whether it
/// has no inside.
pub fn tag(text: &str, at: usize) -> Option<(El, usize, bool)> {
    let bytes = text.as_bytes();
    let mut i = at + 1;
    let name_end = |mut i: usize| {
        while i < bytes.len()
            && !matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'=')
        {
            i += 1;
        }
        i
    };
    let end = name_end(i);
    if end == i {
        return None;
    }
    let mut el = El::new(&text[i..end]);
    i = end;
    loop {
        while bytes.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        match bytes[i] {
            b'>' => return Some((el, i + 1, false)),
            b'/' if bytes.get(i + 1) == Some(&b'>') => return Some((el, i + 2, true)),
            _ => {}
        }
        let end = name_end(i);
        if end == i {
            return None;
        }
        let name = &text[i..end];
        i = end;
        while bytes.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        if bytes[i] != b'=' {
            return None;
        }
        i += 1;
        while bytes.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        let quote = bytes[i];
        if !matches!(quote, b'"' | b'\'') {
            return None;
        }
        let len = text[i + 1..].find(quote as char)?;
        let value = &text[i + 1..i + 1 + len];
        // It is written back in the other marks.
        el.attrs.push((name.into(), value.replace('"', "&quot;")));
        i += len + 2;
    }
}

/// Reads the element that begins at `at`, and where it ends.
pub fn element(text: &str, at: usize) -> Option<(El, usize)> {
    let mut open: Vec<El> = Vec::new();
    let mut i = at;
    loop {
        let rest = &text[i..];
        if rest.starts_with("</") {
            let done = open.pop()?;
            let end = rest.find('>')?;
            if rest[2..end].trim_end() != done.name {
                return None;
            }
            i += end + 1;
            match open.last_mut() {
                Some(up) => up.kids.push(Node::El(done)),
                None => return Some((done, i)),
            }
        } else if let Some(len) = special_end(rest) {
            open.last_mut()?.kids.push(Node::Raw(rest[..len].into()));
            i += len;
        } else if rest.starts_with('<') {
            let (el, end, empty) = tag(text, i)?;
            i = end;
            if !empty {
                if open.len() >= DEEPEST {
                    return None;
                }
                open.push(el);
                continue;
            }
            match open.last_mut() {
                Some(up) => up.kids.push(Node::El(el)),
                None => return Some((el, i)),
            }
        } else {
            let len = rest.find('<')?;
            open.last_mut()?.kids.push(Node::Raw(rest[..len].into()));
            i += len;
        }
    }
}

/// The element a whole part is, without what stands before it.
pub fn root(text: &str) -> Option<El> {
    let (root, mut end) = element(text, begin(text)?)?;
    // Anything but a comment after it would be lost when it is written back.
    loop {
        end += text[end..].len() - text[end..].trim_start().len();
        match &text[end..] {
            "" => return Some(root),
            rest if rest.starts_with("<![") => return None,
            rest => end += special_end(rest)?,
        }
    }
}

/// Where the first element begins, after the declaration and comments. A document type is not Word's.
pub fn begin(text: &str) -> Option<usize> {
    let mut at = 0;
    loop {
        at += text[at..].find('<')?;
        match special_end(&text[at..]) {
            Some(len) => at += len,
            None if text[at..].starts_with("<!") => return None,
            None => return Some(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_read_is_written_back() {
        let text = "<?xml version=\"1.0\"?>\r\n<!-- a > b --><a x=\"1 &amp; 2\" y=\"'\"><b/>字 &lt;c&gt;<c> </c><!--<d>--><![CDATA[<&]]></a>";
        let at = begin(text).unwrap();
        let (el, end) = element(text, at).unwrap();
        assert_eq!(end, text.len());
        assert_eq!(el.xml(), &text[at..]);
        assert_eq!(el.attr("x").unwrap(), "1 & 2");
        assert_eq!(el.text(), "字 <c><&");
        assert_eq!(root("<a b='\"'/>").unwrap().xml(), "<a b=\"&quot;\"/>");
    }

    #[test]
    fn what_is_broken_is_refused() {
        for no in [
            "",
            "<",
            "<a",
            "<a>",
            "<a></b>",
            "<a b>",
            "<a b=1/>",
            "<a b=\"/>",
            "</a>",
            "<a><b></a></b>",
            "<!DOCTYPE a [<!ENTITY b \"c\">]><a>&b;</a>",
            "<!--",
            "x",
            "<a/><b/>",
            "<a/>x",
            "<a/><![CDATA[x]]>",
        ] {
            assert_eq!(root(no), None, "{no}");
        }
        assert!(root("<a/>\r\n<!-- b --> <?c?>\n").is_some());
        let deep = "<a>".repeat(5000) + &"</a>".repeat(5000);
        assert_eq!(root(&deep), None);
    }

    #[test]
    fn characters_that_xml_does_not_have() {
        assert_eq!(escape("a\u{0}\u{1b}<\"&\u{FFFF}"), "a&lt;&quot;&amp;");
        assert_eq!(
            plain("&#20013;&#x6587;&no;&amp;amp; & &#xD800;"),
            "中文&no;&amp; & &#xD800;"
        );
        assert_eq!(plain("&#0000000065;&#x000000042;&#+67;"), "AB&#+67;");
    }

    #[test]
    fn a_property_goes_where_the_schema_has_it() {
        let order = ["w:rStyle", "w:rFonts", "w:b", "w:i", "w:sz"];
        let mut el = root("<w:rPr><w:rFonts/><w:sz/></w:rPr>").unwrap();
        el.put(El::new("w:i"), &order);
        el.put(El::new("w:b").with("w:val", "0"), &order);
        el.put(El::new("w:b"), &order);
        assert_eq!(el.xml(), "<w:rPr><w:rFonts/><w:b/><w:i/><w:sz/></w:rPr>");
    }
}
