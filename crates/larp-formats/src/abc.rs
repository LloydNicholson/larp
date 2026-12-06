//! ActionScript 3 bytecode: the `abcFile` a movie's `DoABC` tag carries.
//!
//! Reads a file into its constant pool, methods, classes, scripts and method
//! bodies, writes it back, and adds to it: pool entries, traits, methods with
//! bodies assembled by [`Asm`]. Code is kept as bytes and not checked; only
//! the bodies [`Asm`] writes are known to be well formed.

/// A namespace's kinds (`CONSTANT_Namespace` and the rest).
pub const PACKAGE_NAMESPACE: u8 = 0x16;

/// Multiname kinds.
const QNAME: u8 = 0x07;
const QNAME_A: u8 = 0x0D;
const RTQNAME: u8 = 0x0F;
const RTQNAME_A: u8 = 0x10;
const RTQNAME_L: u8 = 0x11;
const RTQNAME_LA: u8 = 0x12;
const MULTINAME: u8 = 0x09;
const MULTINAME_A: u8 = 0x0E;
const MULTINAME_L: u8 = 0x1B;
const MULTINAME_LA: u8 = 0x1C;
const TYPE_NAME: u8 = 0x1D;

/// Method flags with fields of their own.
const HAS_OPTIONAL: u8 = 0x08;
const HAS_PARAM_NAMES: u8 = 0x80;
/// Instance flags with fields of their own.
const CLASS_PROTECTED_NS: u8 = 0x08;
/// Trait attributes: the trait has metadata.
const TRAIT_METADATA: u8 = 0x40;

/// A multiname, as the pool keeps it: its kind and indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Multiname {
    /// `QName` (or `QNameA`): a namespace and a name.
    QName { kind: u8, ns: u32, name: u32 },
    /// `RTQName` (or `RTQNameA`): a name, its namespace at run time.
    RtqName { kind: u8, name: u32 },
    /// `RTQNameL` (or `RTQNameLA`): both at run time.
    RtqNameL { kind: u8 },
    /// `Multiname` (or `MultinameA`): a name in any of a namespace set.
    Multiname { kind: u8, name: u32, ns_set: u32 },
    /// `MultinameL` (or `MultinameLA`): the name at run time, in a set.
    MultinameL { kind: u8, ns_set: u32 },
    /// A parameterised type: a base and its parameters.
    TypeName { base: u32, params: Vec<u32> },
}

/// A method's signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodInfo {
    pub params: Vec<u32>,
    pub return_type: u32,
    pub name: u32,
    pub flags: u8,
    pub options: Vec<(u32, u8)>,
    pub param_names: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub name: u32,
    pub items: Vec<(u32, u32)>,
}

/// What a trait is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TraitKind {
    /// A slot (kind 0) or a constant (kind 6), with its default value's
    /// index and kind when it has one.
    Slot {
        constant: bool,
        slot: u32,
        type_name: u32,
        value: Option<(u32, u8)>,
    },
    /// A method (1), getter (2) or setter (3).
    Method {
        kind: u8,
        disp: u32,
        method: u32,
    },
    Class {
        slot: u32,
        class: u32,
    },
    Function {
        slot: u32,
        function: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trait {
    pub name: u32,
    /// The upper four bits of the kind byte.
    pub attributes: u8,
    pub kind: TraitKind,
    pub metadata: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub name: u32,
    pub super_name: u32,
    pub flags: u8,
    pub protected_ns: u32,
    pub interfaces: Vec<u32>,
    pub init: u32,
    pub traits: Vec<Trait>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pub init: u32,
    pub traits: Vec<Trait>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub init: u32,
    pub traits: Vec<Trait>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exception {
    pub from: u32,
    pub to: u32,
    pub target: u32,
    pub type_name: u32,
    pub var_name: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body {
    pub method: u32,
    pub max_stack: u32,
    pub local_count: u32,
    pub init_scope_depth: u32,
    pub max_scope_depth: u32,
    pub code: Vec<u8>,
    pub exceptions: Vec<Exception>,
    pub traits: Vec<Trait>,
}

/// An `abcFile`. Pool vectors keep index 0, which no entry of the file
/// holds, as a placeholder, so that an index reads its entry directly.
#[derive(Clone, Debug, PartialEq)]
pub struct Abc {
    pub minor: u16,
    pub major: u16,
    pub ints: Vec<i32>,
    pub uints: Vec<u32>,
    /// Doubles as their bits, so that a file writes back as it was read.
    pub doubles: Vec<u64>,
    pub strings: Vec<Vec<u8>>,
    /// Each namespace's kind and name.
    pub namespaces: Vec<(u8, u32)>,
    pub ns_sets: Vec<Vec<u32>>,
    pub multinames: Vec<Multiname>,
    pub methods: Vec<MethodInfo>,
    pub metadata: Vec<Metadata>,
    pub instances: Vec<Instance>,
    pub classes: Vec<Class>,
    pub scripts: Vec<Script>,
    pub bodies: Vec<Body>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from(self.u8()?) | u16::from(self.u8()?) << 8)
    }

    /// A variable-length unsigned integer of up to five bytes.
    fn u32(&mut self) -> Option<u32> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7F).checked_shl(shift).unwrap_or(0);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        Some(value)
    }

    fn bytes(&mut self, len: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(len)?;
        let found = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(found)
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.u32()?).ok()
    }

    /// A list of `count` items read by `item`.
    fn list<T>(
        &mut self,
        count: usize,
        mut item: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        // A count no file of this size could hold is not trusted for room.
        let mut found = Vec::with_capacity(count.min(self.bytes.len()));
        for _ in 0..count {
            found.push(item(self)?);
        }
        Some(found)
    }

    /// A pool's entries after the placeholder at index 0: its count is one
    /// more than its entries, and a count of 0 means none.
    fn pool<T>(
        &mut self,
        placeholder: T,
        item: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        let count = self.count()?;
        let mut pool = vec![placeholder];
        pool.extend(self.list(count.saturating_sub(1), item)?);
        Some(pool)
    }

    fn traits(&mut self) -> Option<Vec<Trait>> {
        let count = self.count()?;
        self.list(count, |r| {
            let name = r.u32()?;
            let kind_byte = r.u8()?;
            let attributes = kind_byte >> 4;
            let kind = match kind_byte & 0x0F {
                kind @ (0 | 6) => {
                    let slot = r.u32()?;
                    let type_name = r.u32()?;
                    let index = r.u32()?;
                    let value = if index == 0 {
                        None
                    } else {
                        Some((index, r.u8()?))
                    };
                    TraitKind::Slot {
                        constant: kind == 6,
                        slot,
                        type_name,
                        value,
                    }
                }
                kind @ 1..=3 => TraitKind::Method {
                    kind,
                    disp: r.u32()?,
                    method: r.u32()?,
                },
                4 => TraitKind::Class {
                    slot: r.u32()?,
                    class: r.u32()?,
                },
                5 => TraitKind::Function {
                    slot: r.u32()?,
                    function: r.u32()?,
                },
                _ => return None,
            };
            let metadata = if attributes & (TRAIT_METADATA >> 4) != 0 {
                let count = r.count()?;
                r.list(count, Reader::u32)?
            } else {
                Vec::new()
            };
            Some(Trait {
                name,
                attributes,
                kind,
                metadata,
            })
        })
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, byte: u8) {
        self.0.push(byte);
    }

    fn u16(&mut self, value: u16) {
        self.0.extend(value.to_le_bytes());
    }

    fn u32(&mut self, mut value: u32) {
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                self.0.push(byte);
                return;
            }
            self.0.push(byte | 0x80);
        }
    }

    fn count(&mut self, count: usize) {
        self.u32(u32::try_from(count).unwrap_or(u32::MAX));
    }

    /// A pool's count, one more than its entries after the placeholder.
    fn pool_count(&mut self, len: usize) {
        self.count(if len <= 1 { 0 } else { len });
    }

    fn traits(&mut self, traits: &[Trait]) {
        self.count(traits.len());
        for t in traits {
            self.u32(t.name);
            let kind = match t.kind {
                TraitKind::Slot { constant: true, .. } => 6,
                TraitKind::Slot {
                    constant: false, ..
                } => 0,
                TraitKind::Method { kind, .. } => kind,
                TraitKind::Class { .. } => 4,
                TraitKind::Function { .. } => 5,
            };
            self.u8(t.attributes << 4 | kind);
            match t.kind {
                TraitKind::Slot {
                    slot,
                    type_name,
                    value,
                    ..
                } => {
                    self.u32(slot);
                    self.u32(type_name);
                    match value {
                        Some((index, kind)) => {
                            self.u32(index);
                            self.u8(kind);
                        }
                        None => self.u32(0),
                    }
                }
                TraitKind::Method { disp, method, .. } => {
                    self.u32(disp);
                    self.u32(method);
                }
                TraitKind::Class { slot, class } => {
                    self.u32(slot);
                    self.u32(class);
                }
                TraitKind::Function { slot, function } => {
                    self.u32(slot);
                    self.u32(function);
                }
            }
            if t.attributes & (TRAIT_METADATA >> 4) != 0 {
                self.count(t.metadata.len());
                for &m in &t.metadata {
                    self.u32(m);
                }
            }
        }
    }
}

/// The index the next entry pushed onto `pool` gets.
fn next(pool: &[impl Sized]) -> u32 {
    u32::try_from(pool.len()).unwrap_or(u32::MAX)
}

impl Abc {
    /// Reads an `abcFile`. `None` when it is cut short, names a kind this
    /// module does not know, or has bytes after its last body.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader { bytes, at: 0 };
        let minor = r.u16()?;
        let major = r.u16()?;
        let ints = r.pool(0, |r| Some(r.u32()?.cast_signed()))?;
        let uints = r.pool(0, Reader::u32)?;
        let doubles = r.pool(0, |r| Some(u64::from_le_bytes(*r.bytes(8)?.first_chunk()?)))?;
        let strings = r.pool(Vec::new(), |r| {
            let len = r.count()?;
            Some(r.bytes(len)?.to_vec())
        })?;
        let namespaces = r.pool((0, 0), |r| Some((r.u8()?, r.u32()?)))?;
        let ns_sets = r.pool(Vec::new(), |r| {
            let count = r.count()?;
            r.list(count, Reader::u32)
        })?;
        let multinames = r.pool(Multiname::RtqNameL { kind: 0 }, |r| {
            Some(match r.u8()? {
                kind @ (QNAME | QNAME_A) => Multiname::QName {
                    kind,
                    ns: r.u32()?,
                    name: r.u32()?,
                },
                kind @ (RTQNAME | RTQNAME_A) => Multiname::RtqName {
                    kind,
                    name: r.u32()?,
                },
                kind @ (RTQNAME_L | RTQNAME_LA) => Multiname::RtqNameL { kind },
                kind @ (MULTINAME | MULTINAME_A) => Multiname::Multiname {
                    kind,
                    name: r.u32()?,
                    ns_set: r.u32()?,
                },
                kind @ (MULTINAME_L | MULTINAME_LA) => Multiname::MultinameL {
                    kind,
                    ns_set: r.u32()?,
                },
                TYPE_NAME => {
                    let base = r.u32()?;
                    let count = r.count()?;
                    Multiname::TypeName {
                        base,
                        params: r.list(count, Reader::u32)?,
                    }
                }
                _ => return None,
            })
        })?;
        let count = r.count()?;
        let methods = r.list(count, |r| {
            let param_count = r.count()?;
            let return_type = r.u32()?;
            let params = r.list(param_count, Reader::u32)?;
            let name = r.u32()?;
            let flags = r.u8()?;
            let options = if flags & HAS_OPTIONAL != 0 {
                let count = r.count()?;
                r.list(count, |r| Some((r.u32()?, r.u8()?)))?
            } else {
                Vec::new()
            };
            let param_names = if flags & HAS_PARAM_NAMES != 0 {
                r.list(param_count, Reader::u32)?
            } else {
                Vec::new()
            };
            Some(MethodInfo {
                params,
                return_type,
                name,
                flags,
                options,
                param_names,
            })
        })?;
        let count = r.count()?;
        let metadata = r.list(count, |r| {
            let name = r.u32()?;
            let count = r.count()?;
            let keys = r.list(count, Reader::u32)?;
            let values = r.list(count, Reader::u32)?;
            Some(Metadata {
                name,
                items: keys.into_iter().zip(values).collect(),
            })
        })?;
        let class_count = r.count()?;
        let instances = r.list(class_count, |r| {
            let name = r.u32()?;
            let super_name = r.u32()?;
            let flags = r.u8()?;
            let protected_ns = if flags & CLASS_PROTECTED_NS != 0 {
                r.u32()?
            } else {
                0
            };
            let count = r.count()?;
            let interfaces = r.list(count, Reader::u32)?;
            Some(Instance {
                name,
                super_name,
                flags,
                protected_ns,
                interfaces,
                init: r.u32()?,
                traits: r.traits()?,
            })
        })?;
        let classes = r.list(class_count, |r| {
            Some(Class {
                init: r.u32()?,
                traits: r.traits()?,
            })
        })?;
        let count = r.count()?;
        let scripts = r.list(count, |r| {
            Some(Script {
                init: r.u32()?,
                traits: r.traits()?,
            })
        })?;
        let count = r.count()?;
        let bodies = r.list(count, |r| {
            let method = r.u32()?;
            let max_stack = r.u32()?;
            let local_count = r.u32()?;
            let init_scope_depth = r.u32()?;
            let max_scope_depth = r.u32()?;
            let len = r.count()?;
            let code = r.bytes(len)?.to_vec();
            let count = r.count()?;
            let exceptions = r.list(count, |r| {
                Some(Exception {
                    from: r.u32()?,
                    to: r.u32()?,
                    target: r.u32()?,
                    type_name: r.u32()?,
                    var_name: r.u32()?,
                })
            })?;
            Some(Body {
                method,
                max_stack,
                local_count,
                init_scope_depth,
                max_scope_depth,
                code,
                exceptions,
                traits: r.traits()?,
            })
        })?;
        (r.at == bytes.len()).then_some(Self {
            minor,
            major,
            ints,
            uints,
            doubles,
            strings,
            namespaces,
            ns_sets,
            multinames,
            methods,
            metadata,
            instances,
            classes,
            scripts,
            bodies,
        })
    }

    /// The file's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer(Vec::new());
        w.u16(self.minor);
        w.u16(self.major);
        w.pool_count(self.ints.len());
        for &value in self.ints.iter().skip(1) {
            w.u32(value.cast_unsigned());
        }
        w.pool_count(self.uints.len());
        for &value in self.uints.iter().skip(1) {
            w.u32(value);
        }
        w.pool_count(self.doubles.len());
        for &value in self.doubles.iter().skip(1) {
            w.0.extend(value.to_le_bytes());
        }
        w.pool_count(self.strings.len());
        for string in self.strings.iter().skip(1) {
            w.count(string.len());
            w.0.extend(string);
        }
        w.pool_count(self.namespaces.len());
        for &(kind, name) in self.namespaces.iter().skip(1) {
            w.u8(kind);
            w.u32(name);
        }
        w.pool_count(self.ns_sets.len());
        for set in self.ns_sets.iter().skip(1) {
            w.count(set.len());
            for &ns in set {
                w.u32(ns);
            }
        }
        w.pool_count(self.multinames.len());
        for name in self.multinames.iter().skip(1) {
            match name {
                &Multiname::QName { kind, ns, name } => {
                    w.u8(kind);
                    w.u32(ns);
                    w.u32(name);
                }
                &Multiname::RtqName { kind, name } => {
                    w.u8(kind);
                    w.u32(name);
                }
                &Multiname::RtqNameL { kind } => w.u8(kind),
                &Multiname::Multiname { kind, name, ns_set } => {
                    w.u8(kind);
                    w.u32(name);
                    w.u32(ns_set);
                }
                &Multiname::MultinameL { kind, ns_set } => {
                    w.u8(kind);
                    w.u32(ns_set);
                }
                Multiname::TypeName { base, params } => {
                    w.u8(TYPE_NAME);
                    w.u32(*base);
                    w.count(params.len());
                    for &p in params {
                        w.u32(p);
                    }
                }
            }
        }
        w.count(self.methods.len());
        for m in &self.methods {
            w.count(m.params.len());
            w.u32(m.return_type);
            for &p in &m.params {
                w.u32(p);
            }
            w.u32(m.name);
            w.u8(m.flags);
            if m.flags & HAS_OPTIONAL != 0 {
                w.count(m.options.len());
                for &(value, kind) in &m.options {
                    w.u32(value);
                    w.u8(kind);
                }
            }
            if m.flags & HAS_PARAM_NAMES != 0 {
                for &n in &m.param_names {
                    w.u32(n);
                }
            }
        }
        w.count(self.metadata.len());
        for m in &self.metadata {
            w.u32(m.name);
            w.count(m.items.len());
            for &(key, _) in &m.items {
                w.u32(key);
            }
            for &(_, value) in &m.items {
                w.u32(value);
            }
        }
        w.count(self.instances.len());
        for i in &self.instances {
            w.u32(i.name);
            w.u32(i.super_name);
            w.u8(i.flags);
            if i.flags & CLASS_PROTECTED_NS != 0 {
                w.u32(i.protected_ns);
            }
            w.count(i.interfaces.len());
            for &n in &i.interfaces {
                w.u32(n);
            }
            w.u32(i.init);
            w.traits(&i.traits);
        }
        for c in &self.classes {
            w.u32(c.init);
            w.traits(&c.traits);
        }
        w.count(self.scripts.len());
        for s in &self.scripts {
            w.u32(s.init);
            w.traits(&s.traits);
        }
        w.count(self.bodies.len());
        for b in &self.bodies {
            w.u32(b.method);
            w.u32(b.max_stack);
            w.u32(b.local_count);
            w.u32(b.init_scope_depth);
            w.u32(b.max_scope_depth);
            w.count(b.code.len());
            w.0.extend(&b.code);
            w.count(b.exceptions.len());
            for e in &b.exceptions {
                for v in [e.from, e.to, e.target, e.type_name, e.var_name] {
                    w.u32(v);
                }
            }
            w.traits(&b.traits);
        }
        w.0
    }

    /// The index of `text` in the string pool, added when it is not there.
    pub fn string(&mut self, text: &str) -> u32 {
        let bytes = text.as_bytes();
        match self.strings.iter().skip(1).position(|s| s == bytes) {
            Some(at) => u32::try_from(at + 1).unwrap_or(u32::MAX),
            None => {
                self.strings.push(bytes.to_vec());
                next(&self.strings) - 1
            }
        }
    }

    /// The text of the string at `index`, when it is UTF-8.
    #[must_use]
    pub fn text(&self, index: u32) -> Option<&str> {
        let at = usize::try_from(index).ok().filter(|&at| at != 0)?;
        std::str::from_utf8(self.strings.get(at)?).ok()
    }

    pub fn int(&mut self, value: i32) -> u32 {
        match self.ints.iter().skip(1).position(|&v| v == value) {
            Some(at) => u32::try_from(at + 1).unwrap_or(u32::MAX),
            None => {
                self.ints.push(value);
                next(&self.ints) - 1
            }
        }
    }

    /// A namespace of `kind` named `name`, added when it is not there.
    pub fn namespace(&mut self, kind: u8, name: &str) -> u32 {
        let name = self.string(name);
        match self
            .namespaces
            .iter()
            .skip(1)
            .position(|&ns| ns == (kind, name))
        {
            Some(at) => u32::try_from(at + 1).unwrap_or(u32::MAX),
            None => {
                self.namespaces.push((kind, name));
                next(&self.namespaces) - 1
            }
        }
    }

    pub fn ns_set(&mut self, set: &[u32]) -> u32 {
        match self.ns_sets.iter().skip(1).position(|s| s == set) {
            Some(at) => u32::try_from(at + 1).unwrap_or(u32::MAX),
            None => {
                self.ns_sets.push(set.to_vec());
                next(&self.ns_sets) - 1
            }
        }
    }

    fn multiname(&mut self, name: Multiname) -> u32 {
        match self.multinames.iter().skip(1).position(|m| *m == name) {
            Some(at) => u32::try_from(at + 1).unwrap_or(u32::MAX),
            None => {
                self.multinames.push(name);
                next(&self.multinames) - 1
            }
        }
    }

    /// The qualified name `local` in the package `package` (`""` for public
    /// names).
    pub fn qname(&mut self, package: &str, local: &str) -> u32 {
        let ns = self.namespace(PACKAGE_NAMESPACE, package);
        let name = self.string(local);
        self.multiname(Multiname::QName {
            kind: QNAME,
            ns,
            name,
        })
    }

    /// A name given at run time, looked up among public names.
    pub fn late_public(&mut self) -> u32 {
        let public = self.namespace(PACKAGE_NAMESPACE, "");
        let ns_set = self.ns_set(&[public]);
        self.multiname(Multiname::MultinameL {
            kind: MULTINAME_L,
            ns_set,
        })
    }

    /// The package and local name of a qualified name at `index`.
    #[must_use]
    pub fn qname_text(&self, index: u32) -> Option<(&str, &str)> {
        let Multiname::QName { ns, name, .. } =
            self.multinames.get(usize::try_from(index).ok()?)?
        else {
            return None;
        };
        let &(_, ns_name) = self.namespaces.get(usize::try_from(*ns).ok()?)?;
        Some((self.text(ns_name).unwrap_or(""), self.text(*name)?))
    }

    /// Adds a method of `params` untyped parameters with `body`; its index.
    pub fn add_method(&mut self, params: usize, body: Body) -> u32 {
        let index = next(&self.methods);
        self.methods.push(MethodInfo {
            params: vec![0; params],
            return_type: 0,
            name: 0,
            flags: 0,
            options: Vec::new(),
            param_names: Vec::new(),
        });
        self.bodies.push(Body {
            method: index,
            ..body
        });
        index
    }

    /// The body of the method at `index`.
    #[must_use]
    pub fn body(&self, method: u32) -> Option<&Body> {
        self.bodies.iter().find(|body| body.method == method)
    }

    pub fn body_mut(&mut self, method: u32) -> Option<&mut Body> {
        self.bodies.iter_mut().find(|body| body.method == method)
    }
}

/// A place in code a branch goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(usize);

/// Assembles a method's code: instructions, and branches to labels placed
/// before or after them.
#[derive(Default)]
pub struct Asm {
    code: Vec<u8>,
    /// Each label's offset, once placed.
    labels: Vec<Option<usize>>,
    /// Where a branch's 24-bit offset is written, and the label it goes to.
    branches: Vec<(usize, Label)>,
}

/// Opcodes [`Asm`] writes.
pub mod op {
    pub const LABEL: u8 = 0x09;
    pub const JUMP: u8 = 0x10;
    pub const IFTRUE: u8 = 0x11;
    pub const IFFALSE: u8 = 0x12;
    pub const IFEQ: u8 = 0x13;
    pub const IFNE: u8 = 0x14;
    pub const IFLT: u8 = 0x15;
    pub const IFGT: u8 = 0x17;
    pub const IFSTRICTNE: u8 = 0x1A;
    pub const PUSHNULL: u8 = 0x20;
    pub const PUSHBYTE: u8 = 0x24;
    pub const PUSHSHORT: u8 = 0x25;
    pub const PUSHTRUE: u8 = 0x26;
    pub const PUSHFALSE: u8 = 0x27;
    pub const POP: u8 = 0x29;
    pub const PUSHSTRING: u8 = 0x2C;
    pub const PUSHSCOPE: u8 = 0x30;
    pub const HASNEXT2: u8 = 0x32;
    pub const NEXTNAME: u8 = 0x1E;
    pub const NEXTVALUE: u8 = 0x23;
    pub const CONSTRUCT: u8 = 0x42;
    pub const CALLPROPERTY: u8 = 0x46;
    pub const RETURNVOID: u8 = 0x47;
    pub const CONSTRUCTSUPER: u8 = 0x49;
    pub const CONSTRUCTPROP: u8 = 0x4A;
    pub const CALLPROPVOID: u8 = 0x4F;
    pub const FINDPROPSTRICT: u8 = 0x5D;
    pub const FINDPROPERTY: u8 = 0x5E;
    pub const GETLEX: u8 = 0x60;
    pub const SETPROPERTY: u8 = 0x61;
    pub const GETLOCAL: u8 = 0x62;
    pub const SETLOCAL: u8 = 0x63;
    pub const GETPROPERTY: u8 = 0x66;
    pub const CONVERT_I: u8 = 0x73;
    pub const COERCE_A: u8 = 0x82;
    pub const INCLOCAL_I: u8 = 0xC2;
    pub const ADD: u8 = 0xA0;
    pub const SUBTRACT: u8 = 0xA1;
    pub const GETLOCAL0: u8 = 0xD0;
}

impl Asm {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn u32(&mut self, mut value: u32) {
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                self.code.push(byte);
                return;
            }
            self.code.push(byte | 0x80);
        }
    }

    /// An instruction without operands.
    pub fn op(&mut self, op: u8) -> &mut Self {
        self.code.push(op);
        self
    }

    /// An instruction with one variable-length operand: a pool index, a
    /// register or a count.
    pub fn op1(&mut self, op: u8, operand: u32) -> &mut Self {
        self.code.push(op);
        self.u32(operand);
        self
    }

    /// An instruction with two variable-length operands: a name and an
    /// argument count, or two registers.
    pub fn op2(&mut self, op: u8, first: u32, second: u32) -> &mut Self {
        self.code.push(op);
        self.u32(first);
        self.u32(second);
        self
    }

    pub fn push_byte(&mut self, value: i8) -> &mut Self {
        self.code.push(op::PUSHBYTE);
        self.code.push(value.cast_unsigned());
        self
    }

    /// Pushes register `register` (0 to 3 in one byte).
    pub fn get_local(&mut self, register: u32) -> &mut Self {
        match u8::try_from(register) {
            Ok(r @ 0..=3) => self.op(op::GETLOCAL0 + r),
            _ => self.op1(op::GETLOCAL, register),
        }
    }

    pub fn set_local(&mut self, register: u32) -> &mut Self {
        match u8::try_from(register) {
            Ok(r @ 0..=3) => self.op(0xD4 + r),
            _ => self.op1(op::SETLOCAL, register),
        }
    }

    /// A label not yet placed.
    pub fn label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() - 1)
    }

    /// Places `label` here. A label a branch goes back to is placed with
    /// `backward`, which writes the `label` instruction the verifier wants
    /// there.
    pub fn place(&mut self, label: Label, backward: bool) -> &mut Self {
        if backward {
            self.code.push(op::LABEL);
        }
        if let Some(slot) = self.labels.get_mut(label.0) {
            *slot = Some(self.code.len() - usize::from(backward));
        }
        self
    }

    /// A branch to `label`.
    pub fn branch(&mut self, op: u8, label: Label) -> &mut Self {
        self.code.push(op);
        self.branches.push((self.code.len(), label));
        self.code.extend([0; 3]);
        self
    }

    /// The code, its branches resolved. `None` when a branch goes to a label
    /// never placed, or farther than 24 bits reach.
    #[must_use]
    pub fn finish(mut self) -> Option<Vec<u8>> {
        for &(at, label) in &self.branches {
            let to = (*self.labels.get(label.0)?)?;
            let from = at + 3;
            let offset = i32::try_from(to).ok()? - i32::try_from(from).ok()?;
            if !(-(1 << 23)..1 << 23).contains(&offset) {
                return None;
            }
            let bytes = offset.to_le_bytes();
            self.code.get_mut(at..at + 3)?.copy_from_slice(&bytes[..3]);
        }
        Some(self.code)
    }
}

#[cfg(test)]
mod tests {
    use super::{Abc, Asm, Body, Multiname, TraitKind, op};

    /// An empty file of version 46.16, with nothing in its pools.
    fn empty() -> Abc {
        Abc::parse(&[16, 0, 46, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap()
    }

    #[test]
    fn an_empty_file_reads_and_writes_back() {
        let bytes = [16, 0, 46, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(Abc::parse(&bytes).unwrap().write(), bytes);
    }

    #[test]
    fn a_file_cut_short_or_with_bytes_after_it_is_not_read() {
        let bytes = [16u8, 0, 46, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(Abc::parse(&bytes[..15]).is_none());
        assert!(Abc::parse(&[&bytes[..], &[0]].concat()).is_none());
    }

    #[test]
    fn what_is_added_writes_and_reads_back_alike() {
        let mut abc = empty();
        let name = abc.qname("our.package", "Ours");
        let late = abc.late_public();
        let minus = abc.int(-5);
        let mut asm = Asm::new();
        let done = asm.label();
        asm.get_local(0)
            .op(op::PUSHSCOPE)
            .op(op::PUSHTRUE)
            .branch(op::IFTRUE, done)
            .op1(op::GETLEX, name)
            .op(op::POP)
            .place(done, false)
            .op(op::RETURNVOID);
        let method = abc.add_method(
            1,
            Body {
                method: 0,
                max_stack: 2,
                local_count: 2,
                init_scope_depth: 0,
                max_scope_depth: 1,
                code: asm.finish().unwrap(),
                exceptions: Vec::new(),
                traits: Vec::new(),
            },
        );

        let read = Abc::parse(&abc.write()).unwrap();

        assert_eq!(read, abc);
        assert_eq!(read.qname_text(name), Some(("our.package", "Ours")));
        assert!(matches!(
            read.multinames[late as usize],
            Multiname::MultinameL { .. }
        ));
        assert_eq!(read.ints[minus as usize], -5);
        assert_eq!(
            read.body(method).unwrap().code[..5],
            [0xD0, 0x30, 0x26, 0x11, 3]
        );
        // Asked again, each entry is the one already there.
        let mut again = read.clone();
        assert_eq!(again.qname("our.package", "Ours"), name);
        assert_eq!(again.int(-5), minus);
        assert_eq!(again, read);
    }

    #[test]
    fn a_backward_branch_goes_to_its_label_instruction() {
        let mut asm = Asm::new();
        let top = asm.label();
        asm.op(op::PUSHFALSE)
            .place(top, true)
            .op(op::PUSHTRUE)
            .branch(op::IFTRUE, top);
        let code = asm.finish().unwrap();
        // pushfalse, label, pushtrue, iftrue -6: from the byte after the
        // branch (7) back to the label (1).
        assert_eq!(code, [0x27, 0x09, 0x26, 0x11, 0xFA, 0xFF, 0xFF]);
    }

    #[test]
    fn a_branch_to_a_label_never_placed_is_refused() {
        let mut asm = Asm::new();
        let nowhere = asm.label();
        asm.branch(op::JUMP, nowhere);
        assert!(asm.finish().is_none());
    }

    #[test]
    fn traits_of_every_kind_write_and_read_back() {
        let mut abc = empty();
        let name = abc.qname("", "slot");
        let value = abc.int(7);
        abc.scripts.push(super::Script {
            init: 0,
            traits: vec![
                super::Trait {
                    name,
                    attributes: 0,
                    kind: TraitKind::Slot {
                        constant: false,
                        slot: 1,
                        type_name: 0,
                        value: Some((value, 0x03)),
                    },
                    metadata: Vec::new(),
                },
                super::Trait {
                    name,
                    attributes: 4,
                    kind: TraitKind::Method {
                        kind: 2,
                        disp: 0,
                        method: 0,
                    },
                    metadata: vec![0],
                },
                super::Trait {
                    name,
                    attributes: 0,
                    kind: TraitKind::Class { slot: 2, class: 0 },
                    metadata: Vec::new(),
                },
            ],
        });
        assert_eq!(Abc::parse(&abc.write()).unwrap(), abc);
    }

    /// Every script of every movie in `LARP_GFX_MOVIES` (a folder of movies,
    /// as `LARP_MOVIE_DUMP` writes them) reads and writes back unchanged.
    #[test]
    #[ignore = "needs movies outside the repository"]
    fn the_title_s_scripts_write_back_unchanged() {
        let dir = std::env::var("LARP_GFX_MOVIES").unwrap();
        let mut read = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            let Some(movie) = crate::gfx::Movie::parse(&bytes) else {
                continue;
            };
            for body in movie.tag_bodies(crate::gfx::DO_ABC) {
                let file = &body[crate::gfx::abc_start(body).unwrap()..];
                let abc = Abc::parse(file).unwrap_or_else(|| panic!("{}", path.display()));
                assert!(abc.write() == file, "{}", path.display());
                read += 1;
            }
        }
        assert!(read > 0);
    }
}
