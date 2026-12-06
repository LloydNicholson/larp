//! Prompts that change on a screen already showing them.
//!
//! A screen loads the icon movie once and builds each prompt's picture from
//! it as the prompt is shown (`InputIconV2.init`, Series 1.0.2.1), so a
//! style change reached only screens opened after it. [`following`] adds
//! code to the icon movie a screen loads: each picture it builds is kept in
//! a list, and twice a second the movie loads [`MARKER_NAME`], which the
//! hook answers with a [`marker`] whose length says the style now. When
//! that is not the style the movie was drawn in, the movie loads
//! [`PLAIN_NAME`], which the hook answers with the icon movie in the new
//! style under other class names ([`plain`]), and each kept picture hides
//! what it drew and shows the plain movie's picture of its icon instead.
//! When the style comes back, each picture shows its own again.
//!
//! The code, as ActionScript, on the icon movie's document class:
//!
//! ```text
//! static var larpOwn = <style drawn>, larpShown = <style drawn>, larpWant;
//! static var larpPictures, larpMarker, larpPending, larpPlain;
//! static function larpRegister(p) {          // each picture's constructor
//!     if (!larpPictures) { larpPictures = new Dictionary(true);
//!         larpMarker = new Loader();
//!         larpMarker.contentLoaderInfo.addEventListener(Event.COMPLETE, larpMarked);
//!         setInterval(larpTick, 500); }
//!     larpPictures[p] = null;
//!     if (larpShown != larpOwn) larpDress(p);
//! }
//! static function larpTick() { larpMarker.load(new URLRequest(MARKER_NAME)); }
//! static function larpMarked(e) {
//!     var s = int(larpMarker.contentLoaderInfo.bytesTotal - MARKER_BYTES);
//!     if (s < 0 || s > 2 || s == larpShown) return;
//!     if (s == larpOwn) { larpShown = s; larpPlain = larpPending = null;
//!         for (var p in larpPictures) larpUndress(p); return; }
//!     if (s == larpWant && larpPending) return;
//!     larpWant = s; larpPending = new Loader();
//!     larpPending.contentLoaderInfo.addEventListener(Event.COMPLETE, larpPlained);
//!     larpPending.load(new URLRequest(PLAIN_NAME));
//! }
//! static function larpPlained(e) {
//!     if (!larpPending || e.target != larpPending.contentLoaderInfo) return;
//!     larpPlain = larpPending; larpPending = null; larpShown = larpWant;
//!     for (var p in larpPictures) larpDress(p);
//! }
//! static function larpDress(p) {
//!     larpUndress(p);
//!     if (!larpPlain) return;
//!     var d = new (larpPlain.contentLoaderInfo.applicationDomain.getDefinition(
//!         PLAIN_ROOT + "." + getQualifiedClassName(p).replace("::", ".")))();
//!     for (var i = 0; i < p.numChildren; i++) p.getChildAt(i).visible = false;
//!     p.addChild(d); larpPictures[p] = d;
//! }
//! static function larpUndress(p) {
//!     var d = larpPictures[p];
//!     if (d) { p.removeChild(d); larpPictures[p] = null; }
//!     for (var i = 0; i < p.numChildren; i++) p.getChildAt(i).visible = true;
//! }
//! ```
//!
//! The clock is `setInterval`, not a `Timer`: the title's UI runtime builds
//! a `Timer`'s event from a class pointer it never fills in, and the first
//! tick crashed the title, even with `TimerEvent` named. A function given
//! to `setInterval` is called with no event built. The loads' events are
//! named by their class's constant, as the title's own scripts name them.
//!
//! The pictures are kept by weak keys, so a screen's picture that goes is
//! not held. Each screen that loads the icon movie runs its own copy.

use larp_formats::abc::{Abc, Asm, Body, Trait, TraitKind, op};
use larp_formats::gfx::{self, Movie};

/// The name the icon movie loads to learn the style now.
pub(crate) const MARKER_NAME: &str = "larp_prompt_style.gfx";
/// The name the icon movie loads for the pictures in the style now.
pub(crate) const PLAIN_NAME: &str = "larp_prompt_icons.gfx";
/// The package the plain movie's classes are put under, before their own.
const PLAIN_ROOT: &str = "larp_plain";
/// How often the movie asks for the style, in milliseconds.
const POLL_MS: u32 = 500;
/// The highest style number: 0 the title's own, 1 key caps, 2 PlayStation.
const HIGHEST_STYLE: i8 = 2;

/// The code of a picture class's constructor as the title has it: `this`
/// in scope, the base class's constructor, return.
pub(crate) const STOCK_CONSTRUCTOR: [u8; 6] = [
    op::GETLOCAL0,
    op::PUSHSCOPE,
    op::GETLOCAL0,
    op::CONSTRUCTSUPER,
    0,
    op::RETURNVOID,
];

/// A trait's default value kind: an `int` from the pool.
const INT_VALUE: u8 = 0x03;

/// The marker the hook answers [`MARKER_NAME`] with while `style` is the
/// style now: an empty movie with the icon movie `movie`'s header and its
/// exporter's note and settings, as long as the style's number more than
/// its marker of style 0. A screen loads only a movie of its own kind:
/// without the settings that say ActionScript 3, the marker never finished
/// loading on a screen and the style it gave was never read.
pub(crate) fn marker(movie: &[u8], style: u8) -> Option<Vec<u8>> {
    Movie::parse(movie)?.padded_copy(&[gfx::EXPORTER_INFO, gfx::FILE_ATTRIBUTES], style)
}

/// The icon movie's document class and picture classes, from its class
/// table: the package they share, and the picture classes' local names.
struct Classes {
    package: String,
    document: String,
    pictures: Vec<String>,
}

fn classes(movie: &Movie) -> Option<Classes> {
    let table = movie.classes()?;
    let split = |name: &[u8]| {
        let name = std::str::from_utf8(name).ok()?;
        let (package, local) = name.rsplit_once('.')?;
        Some((package.to_owned(), local.to_owned()))
    };
    let (package, document) = split(table.iter().find(|(id, _)| *id == 0)?.1)?;
    let pictures = table
        .iter()
        .filter(|(id, _)| *id != 0)
        .filter_map(|(_, name)| split(name))
        .filter(|(p, _)| *p == package)
        .map(|(_, local)| local)
        .collect();
    Some(Classes {
        package,
        document,
        pictures,
    })
}

/// The movie's one script: the bytes before its file, and the file.
fn script<'a>(movie: &Movie<'a>) -> Option<(&'a [u8], Abc)> {
    let mut bodies = movie.tag_bodies(gfx::DO_ABC);
    let body = bodies.next()?;
    if bodies.next().is_some() {
        return None;
    }
    let start = gfx::abc_start(body)?;
    Some((body.get(..start)?, Abc::parse(body.get(start..)?)?))
}

/// The movie with its script replaced by `abc`, and each class table entry
/// renamed by `rename`.
fn rebuilt(
    movie: &Movie,
    head: &[u8],
    abc: &Abc,
    rename: Option<&dyn Fn(&str) -> String>,
) -> Option<Vec<u8>> {
    let renamed = match rename {
        Some(rename) => {
            let table: Option<Vec<(u16, Vec<u8>)>> = movie
                .classes()?
                .into_iter()
                .map(|(id, name)| Some((id, rename(std::str::from_utf8(name).ok()?).into_bytes())))
                .collect();
            Some(gfx::class_table(&table?)?)
        }
        None => None,
    };
    let script = [head, &abc.write()].concat();
    movie.with_tags(|code, _| match code {
        gfx::DO_ABC => Some(script.clone()),
        gfx::SYMBOL_CLASS => renamed.clone(),
        _ => None,
    })
}

/// The index of the class whose instance is named `local` in `package`.
fn class_named(abc: &Abc, package: &str, local: &str) -> Option<usize> {
    abc.instances
        .iter()
        .position(|instance| abc.qname_text(instance.name) == Some((package, local)))
}

/// The names the added code uses.
struct Names {
    own: u32,
    shown: u32,
    want: u32,
    pictures: u32,
    marker: u32,
    pending: u32,
    plain: u32,
    register: u32,
    tick: u32,
    marked: u32,
    plained: u32,
    dress: u32,
    undress: u32,
    dictionary: u32,
    set_interval: u32,
    loader: u32,
    url_request: u32,
    class_name_of: u32,
    content: u32,
    add_listener: u32,
    load: u32,
    bytes_total: u32,
    domain: u32,
    definition: u32,
    children: u32,
    child_at: u32,
    visible: u32,
    add_child: u32,
    remove_child: u32,
    replace: u32,
    target: u32,
    event: u32,
    complete_type: u32,
    late: u32,
}

impl Names {
    fn add(abc: &mut Abc) -> Self {
        let mut public = |local: &str| abc.qname("", local);
        Self {
            own: public("larpOwn"),
            shown: public("larpShown"),
            want: public("larpWant"),
            pictures: public("larpPictures"),
            marker: public("larpMarker"),
            pending: public("larpPending"),
            plain: public("larpPlain"),
            register: public("larpRegister"),
            tick: public("larpTick"),
            marked: public("larpMarked"),
            plained: public("larpPlained"),
            dress: public("larpDress"),
            undress: public("larpUndress"),
            content: public("contentLoaderInfo"),
            add_listener: public("addEventListener"),
            load: public("load"),
            bytes_total: public("bytesTotal"),
            domain: public("applicationDomain"),
            definition: public("getDefinition"),
            children: public("numChildren"),
            child_at: public("getChildAt"),
            visible: public("visible"),
            add_child: public("addChild"),
            remove_child: public("removeChild"),
            replace: public("replace"),
            target: public("target"),
            complete_type: public("COMPLETE"),
            dictionary: abc.qname("flash.utils", "Dictionary"),
            set_interval: abc.qname("flash.utils", "setInterval"),
            class_name_of: abc.qname("flash.utils", "getQualifiedClassName"),
            loader: abc.qname("flash.display", "Loader"),
            url_request: abc.qname("flash.net", "URLRequest"),
            event: abc.qname("flash.events", "Event"),
            late: abc.late_public(),
        }
    }
}

/// `asm` set to call the static `method` with the picture each key of
/// `larpPictures` names, using registers `object` and `index`.
fn for_each_picture(asm: &mut Asm, n: &Names, method: u32, object: u32, index: u32) {
    let (body, check) = (asm.label(), asm.label());
    asm.push_byte(0)
        .set_local(index)
        .op1(op::GETLEX, n.pictures)
        .op(op::COERCE_A)
        .set_local(object)
        .branch(op::JUMP, check)
        .place(body, true)
        .get_local(0)
        .get_local(object)
        .get_local(index)
        .op(op::NEXTNAME)
        .op2(op::CALLPROPVOID, method, 1)
        .place(check, false)
        .op2(op::HASNEXT2, object, index)
        .branch(op::IFTRUE, body);
}

/// `asm` set to give every child of the picture in register 1 `visible`,
/// counting in register `index`.
fn show_children(asm: &mut Asm, n: &Names, visible: bool, index: u32) {
    let (body, check) = (asm.label(), asm.label());
    asm.push_byte(0)
        .set_local(index)
        .branch(op::JUMP, check)
        .place(body, true)
        .get_local(1)
        .get_local(index)
        .op2(op::CALLPROPERTY, n.child_at, 1)
        .op(if visible { op::PUSHTRUE } else { op::PUSHFALSE })
        .op1(op::SETPROPERTY, n.visible)
        .op1(op::INCLOCAL_I, index)
        .place(check, false)
        .get_local(index)
        .get_local(1)
        .op1(op::GETPROPERTY, n.children)
        .branch(op::IFLT, body);
}

/// `name = new Class(arguments...)`, the class found by `class`, with
/// `arguments` pushed by `push`.
fn construct_into(asm: &mut Asm, name: u32, class: u32, count: u32, push: impl FnOnce(&mut Asm)) {
    asm.op1(op::FINDPROPERTY, name)
        .op1(op::FINDPROPSTRICT, class);
    push(asm);
    asm.op2(op::CONSTRUCTPROP, class, count)
        .op1(op::SETPROPERTY, name);
}

fn set_null(asm: &mut Asm, name: u32) {
    asm.op1(op::FINDPROPERTY, name)
        .op(op::PUSHNULL)
        .op1(op::SETPROPERTY, name);
}

/// The code of each added static method, by name, with its parameter count;
/// `marker_bytes` is the length of the marker of style 0.
fn methods(abc: &mut Abc, n: &Names, marker_bytes: u32) -> Option<Vec<(u32, usize, Vec<u8>)>> {
    let marker_name = abc.string(MARKER_NAME);
    let plain_name = abc.string(PLAIN_NAME);
    let root = abc.string(&format!("{PLAIN_ROOT}."));
    let scope = abc.string("::");
    let dot = abc.string(".");
    let mut found = Vec::new();

    // larpRegister(p)
    let mut asm = Asm::new();
    let (have, done) = (asm.label(), asm.label());
    asm.get_local(0)
        .op(op::PUSHSCOPE)
        .op1(op::GETLEX, n.pictures)
        .branch(op::IFTRUE, have);
    construct_into(&mut asm, n.pictures, n.dictionary, 1, |a| {
        a.op(op::PUSHTRUE);
    });
    construct_into(&mut asm, n.marker, n.loader, 0, |_| {});
    asm.op1(op::GETLEX, n.marker)
        .op1(op::GETPROPERTY, n.content)
        .op1(op::GETLEX, n.event)
        .op1(op::GETPROPERTY, n.complete_type)
        .get_local(0)
        .op1(op::GETPROPERTY, n.marked)
        .op2(op::CALLPROPVOID, n.add_listener, 2)
        .op1(op::FINDPROPSTRICT, n.set_interval)
        .get_local(0)
        .op1(op::GETPROPERTY, n.tick)
        .op1(op::PUSHSHORT, POLL_MS)
        .op2(op::CALLPROPVOID, n.set_interval, 2)
        .place(have, false)
        .op1(op::GETLEX, n.pictures)
        .get_local(1)
        .op(op::PUSHNULL)
        .op1(op::SETPROPERTY, n.late)
        .op1(op::GETLEX, n.shown)
        .op1(op::GETLEX, n.own)
        .branch(op::IFEQ, done)
        .get_local(0)
        .get_local(1)
        .op2(op::CALLPROPVOID, n.dress, 1)
        .place(done, false)
        .op(op::RETURNVOID);
    found.push((n.register, 1, asm.finish()?));

    // larpTick(): called by setInterval with no arguments.
    let mut asm = Asm::new();
    asm.get_local(0)
        .op(op::PUSHSCOPE)
        .op1(op::GETLEX, n.marker)
        .op1(op::FINDPROPSTRICT, n.url_request)
        .op1(op::PUSHSTRING, marker_name)
        .op2(op::CONSTRUCTPROP, n.url_request, 1)
        .op2(op::CALLPROPVOID, n.load, 1)
        .op(op::RETURNVOID);
    found.push((n.tick, 0, asm.finish()?));

    // larpMarked(e): the style in register 2.
    let mut asm = Asm::new();
    let (done, other, load) = (asm.label(), asm.label(), asm.label());
    asm.get_local(0)
        .op(op::PUSHSCOPE)
        .op1(op::GETLEX, n.marker)
        .op1(op::GETPROPERTY, n.content)
        .op1(op::GETPROPERTY, n.bytes_total)
        .op1(op::PUSHSHORT, marker_bytes)
        .op(op::SUBTRACT)
        .op(op::CONVERT_I)
        .set_local(2)
        .get_local(2)
        .push_byte(0)
        .branch(op::IFLT, done)
        .get_local(2)
        .push_byte(HIGHEST_STYLE)
        .branch(op::IFGT, done)
        .get_local(2)
        .op1(op::GETLEX, n.shown)
        .branch(op::IFEQ, done)
        .get_local(2)
        .op1(op::GETLEX, n.own)
        .branch(op::IFNE, other)
        .op1(op::FINDPROPERTY, n.shown)
        .get_local(2)
        .op1(op::SETPROPERTY, n.shown);
    set_null(&mut asm, n.plain);
    set_null(&mut asm, n.pending);
    for_each_picture(&mut asm, n, n.undress, 3, 4);
    asm.branch(op::JUMP, done)
        .place(other, false)
        .get_local(2)
        .op1(op::GETLEX, n.want)
        .branch(op::IFNE, load)
        .op1(op::GETLEX, n.pending)
        .branch(op::IFTRUE, done)
        .place(load, false)
        .op1(op::FINDPROPERTY, n.want)
        .get_local(2)
        .op1(op::SETPROPERTY, n.want);
    construct_into(&mut asm, n.pending, n.loader, 0, |_| {});
    asm.op1(op::GETLEX, n.pending)
        .op1(op::GETPROPERTY, n.content)
        .op1(op::GETLEX, n.event)
        .op1(op::GETPROPERTY, n.complete_type)
        .get_local(0)
        .op1(op::GETPROPERTY, n.plained)
        .op2(op::CALLPROPVOID, n.add_listener, 2)
        .op1(op::GETLEX, n.pending)
        .op1(op::FINDPROPSTRICT, n.url_request)
        .op1(op::PUSHSTRING, plain_name)
        .op2(op::CONSTRUCTPROP, n.url_request, 1)
        .op2(op::CALLPROPVOID, n.load, 1)
        .place(done, false)
        .op(op::RETURNVOID);
    found.push((n.marked, 1, asm.finish()?));

    // larpPlained(e)
    let mut asm = Asm::new();
    let done = asm.label();
    asm.get_local(0)
        .op(op::PUSHSCOPE)
        .op1(op::GETLEX, n.pending)
        .branch(op::IFFALSE, done)
        .get_local(1)
        .op1(op::GETPROPERTY, n.target)
        .op1(op::GETLEX, n.pending)
        .op1(op::GETPROPERTY, n.content)
        .branch(op::IFSTRICTNE, done)
        .op1(op::FINDPROPERTY, n.plain)
        .op1(op::GETLEX, n.pending)
        .op1(op::SETPROPERTY, n.plain);
    set_null(&mut asm, n.pending);
    asm.op1(op::FINDPROPERTY, n.shown)
        .op1(op::GETLEX, n.want)
        .op1(op::SETPROPERTY, n.shown);
    for_each_picture(&mut asm, n, n.dress, 2, 3);
    asm.place(done, false).op(op::RETURNVOID);
    found.push((n.plained, 1, asm.finish()?));

    // larpDress(p): the plain picture in register 3.
    let mut asm = Asm::new();
    let done = asm.label();
    asm.get_local(0)
        .op(op::PUSHSCOPE)
        .get_local(0)
        .get_local(1)
        .op2(op::CALLPROPVOID, n.undress, 1)
        .op1(op::GETLEX, n.plain)
        .branch(op::IFFALSE, done)
        .op1(op::GETLEX, n.plain)
        .op1(op::GETPROPERTY, n.content)
        .op1(op::GETPROPERTY, n.domain)
        .op1(op::PUSHSTRING, root)
        .op1(op::FINDPROPSTRICT, n.class_name_of)
        .get_local(1)
        .op2(op::CALLPROPERTY, n.class_name_of, 1)
        .op1(op::PUSHSTRING, scope)
        .op1(op::PUSHSTRING, dot)
        .op2(op::CALLPROPERTY, n.replace, 2)
        .op(op::ADD)
        .op2(op::CALLPROPERTY, n.definition, 1)
        .op1(op::CONSTRUCT, 0)
        .set_local(3);
    show_children(&mut asm, n, false, 2);
    asm.get_local(1)
        .get_local(3)
        .op2(op::CALLPROPVOID, n.add_child, 1)
        .op1(op::GETLEX, n.pictures)
        .get_local(1)
        .get_local(3)
        .op1(op::SETPROPERTY, n.late)
        .place(done, false)
        .op(op::RETURNVOID);
    found.push((n.dress, 1, asm.finish()?));

    // larpUndress(p): the plain picture in register 3.
    let mut asm = Asm::new();
    let show = asm.label();
    asm.get_local(0)
        .op(op::PUSHSCOPE)
        .op1(op::GETLEX, n.pictures)
        .get_local(1)
        .op1(op::GETPROPERTY, n.late)
        .op(op::COERCE_A)
        .set_local(3)
        .get_local(3)
        .branch(op::IFFALSE, show)
        .get_local(1)
        .get_local(3)
        .op2(op::CALLPROPVOID, n.remove_child, 1)
        .op1(op::GETLEX, n.pictures)
        .get_local(1)
        .op(op::PUSHNULL)
        .op1(op::SETPROPERTY, n.late)
        .place(show, false);
    show_children(&mut asm, n, true, 2);
    asm.op(op::RETURNVOID);
    found.push((n.undress, 1, asm.finish()?));

    Some(found)
}

/// The most values the added methods keep on the stack, and the registers
/// they use.
const MAX_STACK: u32 = 8;
const LOCALS: u32 = 5;

/// The icon movie `movie`, drawn in style `style` (0 the title's own, 1 key
/// caps, 2 PlayStation), with the code that follows a style change on its
/// pictures already shown. `None` when the movie is not laid out as the
/// title's: one script, a document class with a static initialiser, and
/// pictures whose constructors are the stock one.
pub(crate) fn following(movie: &[u8], style: u8) -> Option<Vec<u8>> {
    let marker_bytes = u32::try_from(marker(movie, 0)?.len()).ok()?;
    let movie = Movie::parse(movie)?;
    let Classes {
        package,
        document,
        pictures,
    } = classes(&movie)?;
    let (head, mut abc) = script(&movie)?;
    let main = class_named(&abc, &package, &document)?;
    let main_name = abc.instances.get(main)?.name;
    let depth = abc.body(abc.classes.get(main)?.init)?.init_scope_depth;
    let constructors: Vec<u32> = pictures
        .iter()
        .filter_map(|local| Some(abc.instances.get(class_named(&abc, &package, local)?)?.init))
        .filter(|&init| {
            abc.body(init)
                .is_some_and(|body| body.code == STOCK_CONSTRUCTOR)
        })
        .collect();
    if constructors.is_empty() {
        return None;
    }

    let n = Names::add(&mut abc);
    let style_value = abc.int(i32::from(style));
    let last_slot = abc
        .classes
        .get(main)?
        .traits
        .iter()
        .fold(0, |most, t| match t.kind {
            TraitKind::Slot { slot, .. }
            | TraitKind::Class { slot, .. }
            | TraitKind::Function { slot, .. } => most.max(slot),
            TraitKind::Method { .. } => most,
        });
    let mut traits = Vec::new();
    let slots = [
        (n.own, Some((style_value, INT_VALUE))),
        (n.shown, Some((style_value, INT_VALUE))),
        (n.want, None),
        (n.pictures, None),
        (n.marker, None),
        (n.pending, None),
        (n.plain, None),
    ];
    for (next_slot, (name, value)) in (last_slot + 1..).zip(slots) {
        traits.push(Trait {
            name,
            attributes: 0,
            kind: TraitKind::Slot {
                constant: false,
                slot: next_slot,
                type_name: 0,
                value,
            },
            metadata: Vec::new(),
        });
    }
    for (name, params, code) in methods(&mut abc, &n, marker_bytes)? {
        let method = abc.add_method(
            params,
            Body {
                method: 0,
                max_stack: MAX_STACK,
                local_count: LOCALS,
                init_scope_depth: depth,
                max_scope_depth: depth + 1,
                code,
                exceptions: Vec::new(),
                traits: Vec::new(),
            },
        );
        traits.push(Trait {
            name,
            attributes: 0,
            kind: TraitKind::Method {
                kind: 1,
                disp: 0,
                method,
            },
            metadata: Vec::new(),
        });
    }
    abc.classes.get_mut(main)?.traits.extend(traits);

    let mut registering = Asm::new();
    registering
        .op(op::GETLOCAL0)
        .op(op::PUSHSCOPE)
        .op(op::GETLOCAL0)
        .op1(op::CONSTRUCTSUPER, 0)
        .op1(op::GETLEX, main_name)
        .op(op::GETLOCAL0)
        .op2(op::CALLPROPVOID, n.register, 1)
        .op(op::RETURNVOID);
    let registering = registering.finish()?;
    for init in constructors {
        let body = abc.body_mut(init)?;
        body.code.clone_from(&registering);
        body.max_stack = body.max_stack.max(2);
    }
    rebuilt(&movie, head, &abc, None)
}

/// The icon movie `movie` with its own classes moved under [`PLAIN_ROOT`],
/// so that a screen that has loaded the movie can load this one beside it
/// and find this one's pictures by name. `None` when it is not laid out as
/// the title's ([`following`]).
pub(crate) fn plain(movie: &[u8]) -> Option<Vec<u8>> {
    let movie = Movie::parse(movie)?;
    let Classes { package, .. } = classes(&movie)?;
    let (head, mut abc) = script(&movie)?;
    let moved = |name: &str| format!("{PLAIN_ROOT}.{name}");
    let ours = |text: &[u8]| {
        text.strip_prefix(package.as_bytes())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b":") || rest.starts_with(b"."))
    };
    let mut renamed = 0;
    for string in abc.strings.iter_mut().skip(1) {
        if ours(string) {
            *string = [PLAIN_ROOT.as_bytes(), b".", string].concat();
            renamed += 1;
        }
    }
    if renamed == 0 {
        return None;
    }
    let rename = |name: &str| {
        if ours(name.as_bytes()) {
            moved(name)
        } else {
            name.to_owned()
        }
    };
    rebuilt(&movie, head, &abc, Some(&rename))
}

#[cfg(test)]
mod tests {
    use larp_formats::abc::{Abc, TraitKind, op};
    use larp_formats::gfx::{self, Movie};

    use super::super::fixtures::{PACKAGE, icon_movie, known_icons, scripted_icon_movie};
    use super::{MARKER_NAME, PLAIN_NAME, STOCK_CONSTRUCTOR, following, marker, plain};

    fn abc_of(movie: &[u8]) -> Abc {
        let movie = Movie::parse(movie).unwrap();
        let body = movie.tag_bodies(gfx::DO_ABC).next().unwrap();
        Abc::parse(&body[gfx::abc_start(body).unwrap()..]).unwrap()
    }

    #[test]
    fn a_marker_is_an_empty_movie_of_the_icon_movie_s_kind_as_much_longer_as_its_style() {
        let movie = scripted_icon_movie();

        let base = marker(&movie, 0).unwrap();
        let two = marker(&movie, 2).unwrap();

        assert_eq!(two.len(), base.len() + 2);
        assert_eq!(two[..4], movie[..4]);
        let parsed = Movie::parse(&two).unwrap();
        assert_eq!(parsed.timeline(), Some(Vec::new()));
        assert_eq!(
            parsed.tag_bodies(gfx::FILE_ATTRIBUTES).collect::<Vec<_>>(),
            [&[9u8, 0, 0, 0][..]]
        );
        assert_eq!(parsed.tag_bodies(gfx::EXPORTER_INFO).count(), 1);
        assert_eq!(parsed.tag_bodies(gfx::DO_ABC).count(), 0);
        assert_eq!(parsed.tag_bodies(gfx::SYMBOL_CLASS).count(), 0);
    }

    #[test]
    fn the_following_movie_reads_the_style_as_the_length_past_its_marker_of_style_0() {
        let movie = scripted_icon_movie();
        let base = u8::try_from(marker(&movie, 0).unwrap().len()).unwrap();
        assert!(base < 0x80);

        let abc = abc_of(&following(&movie, 1).unwrap());

        let main = abc
            .instances
            .iter()
            .position(|i| abc.qname_text(i.name) == Some((PACKAGE, "Main")))
            .unwrap();
        let marked = abc.classes[main]
            .traits
            .iter()
            .find_map(|t| match t.kind {
                TraitKind::Method { method, .. }
                    if abc.qname_text(t.name) == Some(("", "larpMarked")) =>
                {
                    Some(method)
                }
                _ => None,
            })
            .unwrap();
        let code = &abc.bodies.iter().find(|b| b.method == marked).unwrap().code;
        assert!(
            code.windows(3)
                .any(|w| w == [op::PUSHSHORT, base, op::SUBTRACT])
        );
    }

    #[test]
    fn the_following_movie_adds_the_code_to_the_document_class_and_registers_each_picture() {
        let movie = scripted_icon_movie();

        let followed = following(&movie, 1).unwrap();

        let (before, after) = (abc_of(&movie), abc_of(&followed));
        let main = after
            .instances
            .iter()
            .position(|i| after.qname_text(i.name) == Some((PACKAGE, "Main")))
            .unwrap();
        let statics: Vec<&str> = after.classes[main]
            .traits
            .iter()
            .map(|t| after.qname_text(t.name).unwrap().1)
            .collect();
        for name in [
            "larpOwn",
            "larpShown",
            "larpPictures",
            "larpRegister",
            "larpMarked",
            "larpDress",
        ] {
            assert!(statics.contains(&name), "{name}");
        }
        // The drawn style is the default of the own and shown styles.
        let own = after.classes[main]
            .traits
            .iter()
            .find(|t| after.qname_text(t.name).unwrap().1 == "larpOwn")
            .unwrap();
        let TraitKind::Slot {
            value: Some((index, _)),
            ..
        } = own.kind
        else {
            panic!("larpOwn has no default");
        };
        assert_eq!(after.ints[index as usize], 1);
        // Every picture's constructor calls larpRegister after its base's.
        let pictures = after
            .instances
            .iter()
            .filter(|i| after.qname_text(i.name).unwrap().1 != "Main");
        for instance in pictures {
            let code = &after.body(instance.init).unwrap().code;
            assert_eq!(code[..5], STOCK_CONSTRUCTOR[..5]);
            assert_eq!(*code.last().unwrap(), op::RETURNVOID);
            assert!(code.len() > STOCK_CONSTRUCTOR.len());
        }
        assert_eq!(after.methods.len(), before.methods.len() + 6);
        assert!(after.strings.iter().any(|s| s == MARKER_NAME.as_bytes()));
        assert!(after.strings.iter().any(|s| s == PLAIN_NAME.as_bytes()));
        // The movie's shapes and sprites are as they were.
        let (before, after) = (
            Movie::parse(&movie).unwrap(),
            Movie::parse(&followed).unwrap(),
        );
        assert_eq!(before.sprites(), after.sprites());
        assert_eq!(before.classes(), after.classes());
    }

    /// The title's UI runtime builds a `Timer`'s event from a class pointer
    /// it never filled in, even once a script has named `TimerEvent`: the
    /// first tick crashed the title (Series 1.0.2.1, a null read at
    /// `+0xd04945` under `+0x4d2f4fd`). A function given to `setInterval`
    /// is called by the same clock with no event built (`+0x45f42d2`), so
    /// the added code asks for the style that way, with a tick that takes
    /// no arguments.
    #[test]
    fn the_following_movie_polls_with_set_interval_and_no_timer() {
        let followed = following(&scripted_icon_movie(), 1).unwrap();

        let abc = abc_of(&followed);
        let names: Vec<(&str, &str)> = (0..abc.multinames.len())
            .filter_map(|i| abc.qname_text(i as u32))
            .collect();
        assert!(names.contains(&("flash.utils", "setInterval")));
        assert!(!names.contains(&("flash.utils", "Timer")));
        assert!(!names.contains(&("flash.events", "TimerEvent")));
        assert!(names.contains(&("flash.events", "Event")));
        assert!(names.contains(&("", "COMPLETE")));
        assert!(
            !abc.strings
                .iter()
                .any(|s| s == b"timer" || s == b"complete")
        );
        let main = abc
            .instances
            .iter()
            .position(|i| abc.qname_text(i.name) == Some((PACKAGE, "Main")))
            .unwrap();
        let tick = abc.classes[main]
            .traits
            .iter()
            .find_map(|t| match t.kind {
                TraitKind::Method { method, .. }
                    if abc.qname_text(t.name) == Some(("", "larpTick")) =>
                {
                    Some(method)
                }
                _ => None,
            })
            .unwrap();
        assert!(abc.methods[tick as usize].params.is_empty());
    }

    #[test]
    fn a_movie_without_a_script_or_stock_pictures_is_not_followed() {
        assert!(following(&icon_movie(&known_icons()), 1).is_none());
        let movie = scripted_icon_movie();
        let mut abc = abc_of(&movie);
        for body in &mut abc.bodies {
            if body.code == STOCK_CONSTRUCTOR {
                body.code.insert(4, op::PUSHNULL);
            }
        }
        let parsed = Movie::parse(&movie).unwrap();
        let changed = parsed
            .with_tags(|code, body| {
                (code == gfx::DO_ABC)
                    .then(|| [&body[..gfx::abc_start(body).unwrap()], &abc.write()].concat())
            })
            .unwrap();
        assert!(following(&changed, 1).is_none());
    }

    #[test]
    fn the_plain_movie_moves_its_own_classes_and_nothing_else() {
        let movie = scripted_icon_movie();

        let moved = plain(&movie).unwrap();

        let classes = Movie::parse(&moved)
            .unwrap()
            .classes()
            .unwrap()
            .into_iter()
            .map(|(_, n)| n.to_vec());
        assert!(
            classes
                .into_iter()
                .all(|name| name.starts_with(b"larp_plain.platform_test.input_icons."))
        );
        let abc = abc_of(&moved);
        assert!(
            abc.instances.iter().all(
                |i| abc.qname_text(i.name).unwrap().0 == "larp_plain.platform_test.input_icons"
            )
        );
        assert_eq!(
            abc.qname_text(abc.instances[0].super_name),
            Some(("flash.display", "Sprite"))
        );
        assert!(plain(&icon_movie(&known_icons())).is_none());
    }

    /// The title's icon movie in `LARP_GFX_MOVIES` (a `LARP_MOVIE_DUMP`
    /// folder) is followed and made plain; both are written to
    /// `LARP_LIVE_OUT` for a look.
    #[test]
    #[ignore = "needs movies outside the repository"]
    fn the_title_s_icon_movie_is_followed_and_made_plain() {
        let dir = std::env::var("LARP_GFX_MOVIES").unwrap();
        let out = std::path::PathBuf::from(std::env::var("LARP_LIVE_OUT").unwrap());
        let mut found = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            if super::super::read_icons(&bytes).is_err() {
                continue;
            }
            let followed = following(&bytes, 0).unwrap();
            let moved = plain(&bytes).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            std::fs::write(out.join(format!("following-{name}")), &followed).unwrap();
            std::fs::write(out.join(format!("plain-{name}")), &moved).unwrap();
            assert!(Movie::parse(&followed).is_some() && Movie::parse(&moved).is_some());
            found += 1;
        }
        assert_eq!(found, 1);
    }
}
