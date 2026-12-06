//! RAGE binary format (`RBF0`): the title's interface files (prefabs,
//! flows) as the archives hold them, e.g. the pause menu's root list.
//!
//! A file is `RBF0`, two 16-bit header words (`fb ff`, `01 00`), then one
//! root element. Every element and value starts with a 16-bit word: its
//! name's index in the order names first appear (low 12 bits) and its kind
//! (high 4 bits). A name seen for the first time follows its word (16-bit
//! length, bytes). Kinds:
//!
//! - 0, element: a 32-bit word (0 in every file seen), a 16-bit count of
//!   attributes (each a word and a value, strings in every file seen), its
//!   children, then `ff ff`;
//! - 1, a 64-bit integer; 2 and 3, true and false (nothing follows);
//!   4, a 64-bit float; 6, a string (16-bit length, bytes).
//!
//! Inside an element, `fd ff` starts its text: a 32-bit length, then the
//! bytes (with their NUL). [`parse`] then [`encode`] gives back the same
//! bytes, so a file can be changed as a tree and written again.

/// Why bytes are not an `RBF0` file this module reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// Where reading stopped.
    pub at: usize,
    pub why: &'static str,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RBF0 at {:#x}: {}", self.at, self.why)
    }
}

/// A typed value: an element's kind 1 to 6, or an attribute's.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Float(f64),
    Str(Vec<u8>),
}

/// One thing inside an element, in file order.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Element(Element),
    /// A named value (kinds 1 to 6).
    Value(Vec<u8>, Value),
    /// The element's text (`fd ff`), with its NUL.
    Text(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: Vec<u8>,
    /// The 32-bit word after the name (0 in every file seen).
    pub word: u32,
    pub attrs: Vec<(Vec<u8>, Value)>,
    pub children: Vec<Node>,
}

/// A whole file: its two header words and its root element.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub header: [u16; 2],
    pub root: Element,
}

const MAGIC: &[u8; 4] = b"RBF0";
const CLOSE: u16 = 0xFFFF;
const TEXT: u16 = 0xFFFD;
/// Elements nested deeper than this are taken for damage.
const DEEPEST: usize = 512;

impl Element {
    pub fn named(&self, name: &str) -> bool {
        self.name == name.as_bytes()
    }

    /// The text of this element up to its first NUL, as a C string reads
    /// (`None` when it has none).
    pub fn text(&self) -> Option<&[u8]> {
        self.children.iter().find_map(|c| match c {
            Node::Text(t) => Some(t.split(|&b| b == 0).next().unwrap_or(t)),
            _ => None,
        })
    }

    /// Replaces this element's text with `text` and a NUL, then `pad` more
    /// NULs (which a reader of the C string never sees).
    pub fn set_text(&mut self, text: &[u8], pad: usize) {
        let mut bytes = text.to_vec();
        bytes.resize(text.len() + 1 + pad, 0);
        match self
            .children
            .iter_mut()
            .find(|c| matches!(c, Node::Text(_)))
        {
            Some(Node::Text(t)) => *t = bytes,
            _ => self.children.push(Node::Text(bytes)),
        }
    }

    pub fn attr(&self, name: &str) -> Option<&Value> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name.as_bytes())
            .map(|(_, v)| v)
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.named(name))
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.elements_mut().find(|e| e.named(name))
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|c| match c {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|c| match c {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    /// The text of the child called `Name` (the object's name).
    pub fn object_name(&self) -> Option<&[u8]> {
        self.child("Name").and_then(Element::text)
    }

    /// Calls `f` on this element and every element under it.
    pub fn visit_mut(&mut self, f: &mut dyn FnMut(&mut Element)) {
        f(self);
        for e in self.elements_mut() {
            e.visit_mut(f);
        }
    }

    /// The first element at or under this one for which `f` holds.
    pub fn find_mut(&mut self, f: &dyn Fn(&Element) -> bool) -> Option<&mut Element> {
        if f(self) {
            return Some(self);
        }
        self.elements_mut().find_map(|e| e.find_mut(f))
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    names: Vec<Vec<u8>>,
}

impl<'a> Reader<'a> {
    fn fail<T>(&self, why: &'static str) -> Result<T, Error> {
        Err(Error { at: self.at, why })
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        match self.bytes.get(self.at..self.at.saturating_add(n)) {
            Some(s) if self.at.checked_add(n).is_some() => {
                self.at += n;
                Ok(s)
            }
            _ => self.fail("cut short"),
        }
    }

    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn short(&mut self) -> Result<Vec<u8>, Error> {
        let n = self.u16()? as usize;
        Ok(self.take(n)?.to_vec())
    }

    /// The name a word refers to, reading it when it is new.
    fn name(&mut self, index: usize) -> Result<Vec<u8>, Error> {
        if index == self.names.len() {
            let name = self.short()?;
            self.names.push(name);
        }
        match self.names.get(index) {
            Some(n) => Ok(n.clone()),
            None => self.fail("a name index past the names read"),
        }
    }

    fn value(&mut self, kind: u16) -> Result<Value, Error> {
        Ok(match kind {
            1 => Value::Int(self.u64()? as i64),
            2 => Value::Bool(true),
            3 => Value::Bool(false),
            4 => Value::Float(f64::from_bits(self.u64()?)),
            6 => Value::Str(self.short()?),
            _ => return self.fail("an unknown kind"),
        })
    }

    /// An element whose word (kind 0) was just read.
    fn element(&mut self, name: Vec<u8>, depth: usize) -> Result<Element, Error> {
        if depth > DEEPEST {
            return self.fail("nested too deep");
        }
        let word = self.u32()?;
        let count = self.u16()?;
        let mut attrs = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let w = self.u16()?;
            let (index, kind) = ((w & 0x0FFF) as usize, w >> 12);
            if kind == 0 || w >= 0xFF00 {
                return self.fail("an attribute that is not a value");
            }
            let n = self.name(index)?;
            let v = self.value(kind)?;
            attrs.push((n, v));
        }
        let mut children = Vec::new();
        loop {
            match self.u16()? {
                CLOSE => break,
                TEXT => {
                    let n = self.u32()? as usize;
                    children.push(Node::Text(self.take(n)?.to_vec()));
                }
                w if w >= 0xFF00 => return self.fail("an unknown marker"),
                w => {
                    let (index, kind) = ((w & 0x0FFF) as usize, w >> 12);
                    let n = self.name(index)?;
                    children.push(if kind == 0 {
                        Node::Element(self.element(n, depth + 1)?)
                    } else {
                        Node::Value(n, self.value(kind)?)
                    });
                }
            }
        }
        Ok(Element {
            name,
            word,
            attrs,
            children,
        })
    }
}

/// Reads a whole file; the root element must end where the bytes do.
pub fn parse(bytes: &[u8]) -> Result<Document, Error> {
    let mut r = Reader {
        bytes,
        at: 0,
        names: Vec::new(),
    };
    if r.take(4)? != MAGIC {
        return r.fail("not RBF0");
    }
    let header = [r.u16()?, r.u16()?];
    let w = r.u16()?;
    if w >> 12 != 0 || w >= 0xFF00 {
        return r.fail("the root is not an element");
    }
    let name = r.name((w & 0x0FFF) as usize)?;
    let root = r.element(name, 0)?;
    if r.at != bytes.len() {
        return r.fail("bytes after the root");
    }
    Ok(Document { header, root })
}

struct Writer {
    out: Vec<u8>,
    names: std::collections::HashMap<Vec<u8>, u16>,
    order: Vec<Vec<u8>>,
}

impl Writer {
    fn short(&mut self, bytes: &[u8]) {
        self.out
            .extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        self.out.extend_from_slice(bytes);
    }

    fn word(&mut self, name: &[u8], kind: u16) {
        match self.names.get(name) {
            Some(&i) => self.out.extend_from_slice(&(i | kind << 12).to_le_bytes()),
            None => {
                let i = self.names.len() as u16;
                self.names.insert(name.to_vec(), i);
                self.order.push(name.to_vec());
                self.out.extend_from_slice(&(i | kind << 12).to_le_bytes());
                self.short(name);
            }
        }
    }

    fn value(&mut self, name: &[u8], v: &Value) {
        match v {
            Value::Int(i) => {
                self.word(name, 1);
                self.out.extend_from_slice(&i.to_le_bytes());
            }
            Value::Bool(b) => self.word(name, if *b { 2 } else { 3 }),
            Value::Float(f) => {
                self.word(name, 4);
                self.out.extend_from_slice(&f.to_bits().to_le_bytes());
            }
            Value::Str(s) => {
                self.word(name, 6);
                self.short(s);
            }
        }
    }

    fn element(&mut self, e: &Element) {
        self.word(&e.name, 0);
        self.out.extend_from_slice(&e.word.to_le_bytes());
        self.out
            .extend_from_slice(&(e.attrs.len() as u16).to_le_bytes());
        for (n, v) in &e.attrs {
            self.value(n, v);
        }
        for c in &e.children {
            match c {
                Node::Element(e) => self.element(e),
                Node::Value(n, v) => self.value(n, v),
                Node::Text(t) => {
                    self.out.extend_from_slice(&TEXT.to_le_bytes());
                    self.out.extend_from_slice(&(t.len() as u32).to_le_bytes());
                    self.out.extend_from_slice(t);
                }
            }
        }
        self.out.extend_from_slice(&CLOSE.to_le_bytes());
    }
}

/// Writes `doc` as the title reads it (names indexed in order of first use).
pub fn encode(doc: &Document) -> Vec<u8> {
    let mut w = Writer {
        out: MAGIC.to_vec(),
        names: Default::default(),
        order: Vec::new(),
    };
    for h in doc.header {
        w.out.extend_from_slice(&h.to_le_bytes());
    }
    w.element(&doc.root);
    w.out
}

/// Where an element lies in a file (or the start of one: the title reads
/// a long file 64 KiB at a time), and the names the file defined before it.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub names: Vec<Vec<u8>>,
}

/// The first element whose `Name` child has the text `name`, as long as it
/// ends within `bytes` (which may stop anywhere after it).
pub fn find_named(bytes: &[u8], name: &[u8]) -> Option<Span> {
    struct Open {
        at: usize,
        names: usize,
        name: Vec<u8>,
        wanted: bool,
    }
    let mut r = Reader {
        bytes,
        at: 0,
        names: Vec::new(),
    };
    if r.take(4).ok()? != MAGIC {
        return None;
    }
    r.u16().ok()?;
    r.u16().ok()?;
    let mut open: Vec<Open> = Vec::new();
    loop {
        let at = r.at;
        let names = r.names.len();
        let w = r.u16().ok()?;
        match w {
            CLOSE => {
                let done = open.pop()?;
                if done.wanted {
                    return Some(Span {
                        start: done.at,
                        end: r.at,
                        names: r.names[..done.names].to_vec(),
                    });
                }
                if open.is_empty() {
                    return None;
                }
            }
            TEXT => {
                let n = r.u32().ok()? as usize;
                let text = r.take(n).ok()?;
                let text = text.split(|&b| b == 0).next().unwrap_or(text);
                if text == name && open.last().is_some_and(|o| o.name == b"Name") && open.len() >= 2
                {
                    let parent = open.len() - 2;
                    if !open.iter().any(|o| o.wanted) {
                        open[parent].wanted = true;
                    }
                }
            }
            w if w >= 0xFF00 => return None,
            w => {
                let (index, kind) = ((w & 0x0FFF) as usize, w >> 12);
                let n = r.name(index).ok()?;
                if kind != 0 {
                    r.value(kind).ok()?;
                    continue;
                }
                r.u32().ok()?;
                for _ in 0..r.u16().ok()? {
                    let aw = r.u16().ok()?;
                    let (ai, ak) = ((aw & 0x0FFF) as usize, aw >> 12);
                    if ak == 0 || aw >= 0xFF00 {
                        return None;
                    }
                    r.name(ai).ok()?;
                    r.value(ak).ok()?;
                }
                if open.len() > DEEPEST {
                    return None;
                }
                open.push(Open {
                    at,
                    names,
                    name: n,
                    wanted: false,
                });
            }
        }
    }
}

/// The element at `span`, and the names the file has defined after it.
pub fn parse_at(bytes: &[u8], span: &Span) -> Result<(Element, Vec<Vec<u8>>), Error> {
    let within = bytes.get(..span.end).ok_or(Error {
        at: span.end,
        why: "past the bytes",
    })?;
    let mut r = Reader {
        bytes: within,
        at: span.start,
        names: span.names.clone(),
    };
    let w = r.u16()?;
    if w >> 12 != 0 || w >= 0xFF00 {
        return r.fail("not an element");
    }
    let name = r.name((w & 0x0FFF) as usize)?;
    let e = r.element(name, 0)?;
    if r.at != span.end {
        return r.fail("the element ends elsewhere");
    }
    Ok((e, r.names))
}

/// `e` written where the file had defined `names` before it, and the names
/// defined after it.
pub fn encode_at(e: &Element, names: &[Vec<u8>]) -> (Vec<u8>, Vec<Vec<u8>>) {
    let mut w = Writer {
        out: Vec::new(),
        names: names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i as u16))
            .collect(),
        order: names.to_vec(),
    };
    w.element(e);
    (w.out, w.order)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small file with every kind: an element with an attribute and text,
    /// names used again, an integer, both booleans, a float and a string.
    fn sample() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"RBF0\xfb\xff\x01\x00");
        // <Root> (index 0, new)
        b.extend_from_slice(b"\x00\x00\x04\x00Root\x00\x00\x00\x00\x00\x00");
        //   <Item type="Panel"> (index 1 new; attribute index 2 new, kind 6)
        b.extend_from_slice(
            b"\x01\x00\x04\x00Item\x00\x00\x00\x00\x01\x00\x02\x60\x04\x00type\x05\x00Panel",
        );
        //     <Name>text</Name> (index 3 new)
        b.extend_from_slice(
            b"\x03\x00\x04\x00Name\x00\x00\x00\x00\x00\x00\xfd\xff\x05\x00\x00\x00abcd\x00\xff\xff",
        );
        //     column = 2 (index 4 new, kind 1)
        b.extend_from_slice(b"\x04\x10\x06\x00column\x02\x00\x00\x00\x00\x00\x00\x00");
        //     Visible = false (index 5 new, kind 3), then true (kind 2, used again)
        b.extend_from_slice(b"\x05\x30\x07\x00Visible\x05\x20");
        //     height = 96.0 (index 6 new, kind 4)
        b.extend_from_slice(b"\x06\x40\x06\x00height");
        b.extend_from_slice(&96.0f64.to_le_bytes());
        //     key = "x" (index 7 new, kind 6)
        b.extend_from_slice(b"\x07\x60\x03\x00key\x01\x00x");
        b.extend_from_slice(b"\xff\xff");
        //   <Item> again (index 1, no attributes) with <Name> again
        b.extend_from_slice(b"\x01\x00\x00\x00\x00\x00\x00\x00\x03\x00\x00\x00\x00\x00\x00\x00\xfd\xff\x02\x00\x00\x00z\x00\xff\xff\xff\xff");
        b.extend_from_slice(b"\xff\xff");
        b
    }

    #[test]
    fn a_file_reads_as_its_tree() {
        let doc = parse(&sample()).unwrap();
        assert_eq!(doc.header, [0xFFFB, 1]);
        assert!(doc.root.named("Root"));
        let items: Vec<_> = doc.root.elements().collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].attr("type"), Some(&Value::Str(b"Panel".to_vec())));
        assert_eq!(items[0].object_name(), Some(&b"abcd"[..]));
        assert_eq!(items[1].object_name(), Some(&b"z"[..]));
        let values: Vec<_> = items[0]
            .children
            .iter()
            .filter_map(|c| match c {
                Node::Value(n, v) => Some((String::from_utf8_lossy(n).into_owned(), v.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            values,
            vec![
                ("column".into(), Value::Int(2)),
                ("Visible".into(), Value::Bool(false)),
                ("Visible".into(), Value::Bool(true)),
                ("height".into(), Value::Float(96.0)),
                ("key".into(), Value::Str(b"x".to_vec())),
            ]
        );
    }

    #[test]
    fn writing_a_read_file_gives_back_its_bytes() {
        let bytes = sample();
        assert_eq!(encode(&parse(&bytes).unwrap()), bytes);
    }

    #[test]
    fn names_are_indexed_again_in_their_new_order() {
        let mut doc = parse(&sample()).unwrap();
        // Without the first Item, the second one defines Item and Name.
        doc.root.children.remove(0);
        let again = parse(&encode(&doc)).unwrap();
        assert_eq!(again, doc);
    }

    #[test]
    fn text_is_replaced_with_its_nul_and_padding() {
        let mut doc = parse(&sample()).unwrap();
        let name = doc.root.find_mut(&|e| e.named("Name")).unwrap();
        name.set_text(b"longer", 3);
        assert_eq!(name.text(), Some(&b"longer"[..]));
        let bytes = encode(&doc);
        assert_eq!(bytes.len(), sample().len() + 2 + 3);
        assert_eq!(parse(&bytes).unwrap(), doc);
    }

    #[test]
    fn damaged_files_are_errors() {
        let good = sample();
        assert!(parse(b"RBF1\xfb\xff\x01\x00").is_err());
        assert!(parse(&good[..good.len() - 1]).is_err(), "cut short");
        let mut extra = good.clone();
        extra.push(0);
        assert!(parse(&extra).is_err(), "bytes after the root");
        let mut far = good.clone();
        far[36] = 0x09; // the attribute's name index skips ahead
        assert!(parse(&far).is_err());
        for n in 0..good.len() {
            let _ = parse(&good[..n]); // never panics
        }
    }

    #[test]
    fn an_element_is_found_in_the_start_of_a_file_and_written_back_in_place() {
        let bytes = sample();
        // The second Item is named "z"; cut the file right after it.
        let whole = find_named(&bytes, b"z").unwrap();
        let cut = &bytes[..whole.end];
        let span = find_named(cut, b"z").unwrap();
        assert_eq!(span, whole);
        // Before it the file defined Root, Item, type, Name, column, Visible, height, key.
        assert_eq!(span.names.len(), 8);
        let (item, after) = parse_at(cut, &span).unwrap();
        assert_eq!(item.object_name(), Some(&b"z"[..]));
        assert_eq!(after, span.names, "no new names in it");
        let (again, names) = encode_at(&item, &span.names);
        assert_eq!(again, &cut[span.start..span.end]);
        assert_eq!(names, after);
        assert_eq!(find_named(&bytes, b"nothing"), None);
        assert_eq!(
            find_named(&bytes[..whole.end - 1], b"z"),
            None,
            "it must end within the bytes"
        );
    }

    #[test]
    fn writing_in_place_tells_of_names_it_defines() {
        let bytes = sample();
        let span = find_named(&bytes, b"z").unwrap();
        let (mut item, _) = parse_at(&bytes, &span).unwrap();
        item.children
            .push(Node::Value(b"fresh".to_vec(), Value::Bool(true)));
        let (_, names) = encode_at(&item, &span.names);
        assert_eq!(names.last().map(Vec::as_slice), Some(&b"fresh"[..]));
        assert_eq!(names.len(), span.names.len() + 1);
    }
}
