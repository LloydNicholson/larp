//! A "Quit game" row in the pause menu, below Settings (build 1.0.2.1).
//!
//! The pause menu's list (Map, Game, Store, Help, Photo Mode, Settings) is
//! the interface file whose stack is `STACK_Navigation_Root_Index`, an
//! [`rbf`] file the title reads whole through DirectStorage. Each row is a
//! panel named `PREFAB_List_Item_*`: its behaviours (the selectable one
//! follows a flow link when the row is chosen), then its children (icons
//! and the `TXT_Label` text). The pause screen's flow already has the link
//! `to_game_exit` (the Game page's Exit: the "Quit Game" warning, then the
//! scripts' `EXIT_GAME`, which `larp-hle`'s `exitgame` turns into ending
//! the title).
//!
//! The list the title shows is a copy inside the pause screen's own file
//! (106,766 bytes, read as 64 KiB and the rest; the list ends at
//! `0xc790`), so [`add_quit_row`] changes the list in place within the
//! first read: it copies the Settings row after it with that link, the
//! Exit item's label (`PM_PANE_EXIT`) and the Game row's icon. Nothing
//! else may move, so the list keeps its size: every row but the first (the
//! one where the file names much of what rows hold first) gives up what is
//! never seen, its divider (`PRE_Divider`, hidden in every row) and its
//! screen reader narration on focus, and the new row has no alert dot.
//! What is left over pads the new row's name with NULs, which the name, a
//! C string, never shows.

use crate::rbf::{self, Element, Node};

/// The pause list's stack.
const STACK: &[u8] = b"STACK_Navigation_Root_Index";
const SETTINGS: &[u8] = b"PREFAB_List_Item_Settings";
const SETTINGS_LINK: &[u8] = b"to_settings";
const SETTINGS_LABEL: &[u8] = b"PM_INDX_SET";
const SETTINGS_ICON: &[u8] = b"index_settings";
const SETTINGS_ICON_FOCUSED: &[u8] = b"index_settings_focus";

/// The new row's name, link, label and icons.
pub const QUIT: &[u8] = b"PREFAB_List_Item_Quit";
pub const QUIT_LINK: &[u8] = b"to_game_exit";
pub const QUIT_LABEL: &[u8] = b"PM_PANE_EXIT";
const QUIT_ICON: &[u8] = b"index_game";
const QUIT_ICON_FOCUSED: &[u8] = b"index_game_focus";

/// What rows give up for the new one's room.
const DIVIDER: &[u8] = b"PRE_Divider";
const NARRATION: &[u8] = b"rage__fwuiNarrationSourceOnFocusBehavior";

/// Whether `bytes` may hold the pause list (cheap; [`add_quit_row`]
/// decides).
pub fn might_be_the_pause_list(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RBF0")
        && memchr::memmem::find(bytes, STACK).is_some()
        && memchr::memmem::find(bytes, SETTINGS).is_some()
}

/// Puts a Quit row after Settings into `bytes`, the pause list's file or
/// the start of a longer file holding the list (the pause screen's, read
/// 64 KiB at a time), in place: nothing outside the list moves and the
/// file's names keep their order, so what the title reads after it stays
/// good. Whether it did (no: not that file, already changed, or no room).
pub fn add_quit_row(bytes: &mut [u8]) -> bool {
    if !might_be_the_pause_list(bytes) {
        return false;
    }
    let Some(span) = rbf::find_named(bytes, STACK) else {
        return false;
    };
    let Ok((mut stack, names_after)) = rbf::parse_at(bytes, &span) else {
        return false;
    };
    let Some(rows) = stack.child_mut("Children").map(|c| &mut c.children) else {
        return false;
    };
    let is_row =
        |n: &Node, name: &[u8]| matches!(n, Node::Element(e) if e.object_name() == Some(name));
    if rows.iter().any(|n| is_row(n, QUIT)) {
        return false;
    }
    let Some(at) = rows.iter().position(|n| is_row(n, SETTINGS)) else {
        return false;
    };
    let Node::Element(settings) = &rows[at] else {
        return false;
    };
    let mut quit = settings.clone();
    let mut changed = [false; 4];
    quit.visit_mut(&mut |e| {
        let (to, which): (&[u8], usize) = match (e.name.as_slice(), e.text()) {
            (b"Link", Some(SETTINGS_LINK)) => (QUIT_LINK, 0),
            (b"Name", Some(SETTINGS)) => (QUIT, 1),
            (b"Text", Some(SETTINGS_LABEL)) => (QUIT_LABEL, 2),
            (b"Texture", Some(SETTINGS_ICON)) => (QUIT_ICON, 3),
            (b"Texture", Some(SETTINGS_ICON_FOCUSED)) => (QUIT_ICON_FOCUSED, 3),
            _ => return,
        };
        e.set_text(to, 0);
        changed[which] = true;
    });
    if changed.contains(&false) {
        return false;
    }
    // The new row never alerts either.
    quit.visit_mut(&mut |e| {
        e.children
            .retain(|c| !matches!(c, Node::Element(x) if unseen(x) || alert(x)))
    });
    rows.insert(at + 1, Node::Element(quit));
    // The first row is where the file names much of what rows hold first;
    // it keeps everything, so the names keep their order.
    for row in rows.iter_mut().skip(1) {
        if let Node::Element(r) = row
            && r.object_name()
                .is_some_and(|n| n.starts_with(b"PREFAB_List_Item_"))
        {
            r.visit_mut(&mut |e| {
                e.children
                    .retain(|c| !matches!(c, Node::Element(x) if unseen(x)))
            });
        }
    }
    let size = span.end - span.start;
    let (out, names) = rbf::encode_at(&stack, &span.names);
    let Some(room) = size.checked_sub(out.len()) else {
        return false;
    };
    if names != names_after {
        return false;
    }
    let Some(quit) = stack.find_mut(&|e| e.object_name() == Some(QUIT)) else {
        return false;
    };
    let Some(name) = quit.child_mut("Name") else {
        return false;
    };
    name.set_text(QUIT, room);
    let (out, names) = rbf::encode_at(&stack, &span.names);
    if out.len() != size || names != names_after {
        return false;
    }
    bytes[span.start..span.end].copy_from_slice(&out);
    true
}

/// A row's hidden divider or its narration behaviour.
fn unseen(e: &Element) -> bool {
    e.object_name() == Some(DIVIDER)
        || matches!(e.attr("type"), Some(rbf::Value::Str(t)) if t == NARRATION)
}

/// A row's alert dot and its halo.
fn alert(e: &Element) -> bool {
    matches!(e.object_name(), Some(b"Cir_Alert" | b"IMG_Alert_Halo"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rbf::{Document, Value};

    fn el(name: &str, children: Vec<Node>) -> Element {
        Element {
            name: name.into(),
            word: 0,
            attrs: vec![],
            children,
        }
    }

    fn typed(ty: &str, children: Vec<Node>) -> Node {
        Node::Element(Element {
            name: b"Item".to_vec(),
            word: 0,
            attrs: vec![(b"type".to_vec(), Value::Str(ty.into()))],
            children,
        })
    }

    fn text(name: &str, t: &str) -> Node {
        let mut e = el(name, vec![]);
        e.set_text(t.as_bytes(), 0);
        Node::Element(e)
    }

    fn named(ty: &str, name: &str, mut children: Vec<Node>) -> Node {
        children.insert(0, text("Name", name));
        typed(ty, children)
    }

    /// A row as the title's file has it (trimmed to what this module reads).
    fn row(what: &str, link: Option<&str>, label: &str, icon: &str) -> Node {
        let mut selectable = vec![text("Name", "selectable")];
        if let Some(link) = link {
            selectable.push(Node::Element(el("FlowOp", vec![text("Link", link)])));
        }
        let behaviours = vec![
            typed("uiScreenFocusableBehavior", vec![text("Name", "focusable")]),
            typed("uiScreenSelectableBehavior", selectable),
            typed(
                "rage__fwuiNarrationSourceOnFocusBehavior",
                vec![text("UIObjectPath", "GRD_List_Item_Content.TXT_Label")],
            ),
            typed(
                "rage__fwuiDisplayObjectBehavior",
                vec![text("SymbolName", "flash.display.Sprite")],
            ),
        ];
        let content = named(
            "rage__fwuiGrid",
            "GRD_List_Item_Content",
            vec![Node::Element(el(
                "Children",
                vec![
                    named(
                        "rage__fwuiPanel",
                        "PAN_Icon",
                        vec![Node::Element(el(
                            "Children",
                            vec![
                                named("UIImage", "IMG_Icon", vec![text("Texture", icon)]),
                                named(
                                    "UIImage",
                                    "IMG_Icon_Focused",
                                    vec![text("Texture", &format!("{icon}_focus"))],
                                ),
                            ],
                        ))],
                    ),
                    named(
                        "UICircle",
                        "Cir_Alert",
                        vec![Node::Value(b"Visible".to_vec(), Value::Bool(false))],
                    ),
                    named(
                        "UIImage",
                        "IMG_Alert_Halo",
                        vec![text("Texture", "alert_halo")],
                    ),
                    named("UIText", "TXT_Label", vec![text("Text", label)]),
                ],
            ))],
        );
        let divider = named(
            "rage__fwuiPanel",
            "PRE_Divider",
            vec![
                Node::Value(b"Visible".to_vec(), Value::Bool(false)),
                named(
                    "UIRectangle",
                    "RECT_Divider",
                    vec![text("Style", "DIVIDER_LIGHT_GRADIENT_FADE_RIGHT")],
                ),
            ],
        );
        typed(
            "rage__fwuiPanel",
            vec![
                Node::Element(el(
                    "BehaviorSet",
                    vec![Node::Element(el("Behaviors", behaviours))],
                )),
                text("Name", &format!("PREFAB_List_Item_{what}")),
                Node::Element(el(
                    "Children",
                    vec![
                        named("UIRectangle", "RECT_Background", vec![]),
                        content,
                        divider,
                    ],
                )),
            ],
        )
    }

    /// A screen holding the list, then more that names things the list
    /// does not (as the pause screen's file goes on past it).
    fn pause_screen(rows: Vec<Node>) -> Vec<u8> {
        let stack = named(
            "rage__fwuiStackPanel",
            "STACK_Navigation_Root_Index",
            vec![Node::Element(el("Children", rows))],
        );
        let after = named(
            "UIText",
            "TXT_Paused",
            vec![
                text("Text", "MS_PAUSED"),
                Node::Value(b"FontSize".to_vec(), Value::Float(32.0)),
                Node::Element(el("Narration", vec![text("UIObjectPath", "TXT_Paused")])),
            ],
        );
        let doc = Document {
            header: [0xFFFB, 1],
            root: el(
                "UIScreen",
                vec![Node::Element(el("Children", vec![stack, after]))],
            ),
        };
        rbf::encode(&doc)
    }

    fn the_screen() -> Vec<u8> {
        pause_screen(vec![
            row("Map", None, "PM_INDX_MAP", "index_map"),
            row("Game", None, "PM_INDX_GAME", "index_game"),
            row("Help", None, "PM_INDX_HELP", "index_help"),
            row("PhotoMode", None, "PM_INDX_PHOTOMODE", "index_photomode"),
            row(
                "Settings",
                Some("to_settings"),
                "PM_INDX_SET",
                "index_settings",
            ),
        ])
    }

    fn with_row(bytes: &[u8]) -> Option<Vec<u8>> {
        let mut b = bytes.to_vec();
        add_quit_row(&mut b).then_some(b)
    }

    fn rows(bytes: &[u8]) -> Vec<Element> {
        let mut doc = rbf::parse(bytes).unwrap();
        let stack = doc
            .root
            .find_mut(&|e| e.object_name() == Some(STACK))
            .unwrap();
        stack
            .child("Children")
            .unwrap()
            .elements()
            .cloned()
            .collect()
    }

    fn texts(e: &Element, name: &str) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut e = e.clone();
        e.visit_mut(&mut |x| {
            if x.named(name) {
                out.push(x.text().unwrap_or_default().to_vec());
            }
        });
        out
    }

    fn count(e: &Element, f: &dyn Fn(&Element) -> bool) -> usize {
        let mut n = 0;
        let mut e = e.clone();
        e.visit_mut(&mut |x| n += f(x) as usize);
        n
    }

    #[test]
    fn the_quit_row_follows_settings_and_nothing_else_moves() {
        let before = the_screen();
        assert!(might_be_the_pause_list(&before));
        let after = with_row(&before).expect("the row fits");
        assert_eq!(after.len(), before.len());
        let span = rbf::find_named(&before, STACK).unwrap();
        assert_eq!(after[..span.start], before[..span.start]);
        assert_eq!(after[span.end..], before[span.end..]);
        let names: Vec<_> = rows(&after)
            .iter()
            .map(|r| r.object_name().unwrap().to_vec())
            .collect();
        assert_eq!(
            names,
            ["Map", "Game", "Help", "PhotoMode", "Settings", "Quit"]
                .map(|w| format!("PREFAB_List_Item_{w}").into_bytes())
                .to_vec()
        );
        let quit = rows(&after).pop().unwrap();
        assert_eq!(texts(&quit, "Link"), vec![QUIT_LINK.to_vec()]);
        assert_eq!(texts(&quit, "Text"), vec![QUIT_LABEL.to_vec()]);
        assert_eq!(
            texts(&quit, "Texture"),
            vec![b"index_game".to_vec(), b"index_game_focus".to_vec()]
        );
        assert_eq!(count(&quit, &alert), 0, "no alert dot");
        let settings = &rows(&after)[4];
        assert_eq!(texts(settings, "Link"), vec![b"to_settings".to_vec()]);
        assert_eq!(texts(settings, "Text"), vec![b"PM_INDX_SET".to_vec()]);
    }

    #[test]
    fn rows_after_the_first_give_up_only_their_hidden_divider_and_narration() {
        let after = with_row(&the_screen()).unwrap();
        let rows = rows(&after);
        assert_eq!(count(&rows[0], &unseen), 2, "the first row keeps all");
        for r in &rows[1..] {
            assert_eq!(
                count(r, &unseen),
                0,
                "{:?}",
                String::from_utf8_lossy(r.object_name().unwrap())
            );
            assert_eq!(
                texts(r, "Texture").len(),
                if r.object_name() == Some(QUIT) { 2 } else { 3 },
                "icons kept"
            );
            assert_eq!(texts(r, "SymbolName").len(), 1, "other behaviours kept");
        }
    }

    #[test]
    fn the_start_of_a_longer_file_takes_the_row() {
        let whole = the_screen();
        let span = rbf::find_named(&whole, STACK).unwrap();
        let cut = span.end + 7; // a read that stops inside what follows
        let mut first = whole[..cut].to_vec();
        assert!(add_quit_row(&mut first));
        let mut joined = first;
        joined.extend_from_slice(&whole[cut..]);
        assert_eq!(joined, with_row(&whole).unwrap());
        let mut early = whole[..span.end - 1].to_vec();
        assert!(
            !add_quit_row(&mut early),
            "a read that stops inside the list"
        );
    }

    #[test]
    fn a_list_without_room_or_settings_or_already_changed_is_left_alone() {
        let mut tight = rbf::parse(&the_screen()).unwrap();
        tight.root.visit_mut(&mut |e| {
            e.children
                .retain(|c| !matches!(c, Node::Element(x) if unseen(x)))
        });
        let tight = rbf::encode(&tight);
        assert_eq!(with_row(&tight), None);
        let no_settings = pause_screen(vec![row("Map", None, "PM_INDX_MAP", "index_map")]);
        assert_eq!(with_row(&no_settings), None);
        let once = with_row(&the_screen()).unwrap();
        assert_eq!(with_row(&once), None);
        assert_eq!(with_row(b"RBF0 not really"), None);
    }

    /// The title's own files, when copies inflated from `data.rpf` are
    /// named (skipped otherwise): `LARP_PAUSE_SCREEN_RBF`, the pause
    /// screen's whole file (its list is the one shown; the title reads its
    /// first 64 KiB, then the rest), and `LARP_PAUSE_LIST_RBF`, the list's
    /// own prefab file.
    #[test]
    fn the_titles_pause_screen_takes_the_row_in_its_first_read() {
        let Ok(path) = std::env::var("LARP_PAUSE_SCREEN_RBF") else {
            return;
        };
        let whole = std::fs::read(path).unwrap();
        let mut first = whole[..0x1_0000].to_vec();
        assert!(add_quit_row(&mut first));
        let mut joined = first;
        joined.extend_from_slice(&whole[0x1_0000..]);
        let names: Vec<_> = rows(&joined)
            .iter()
            .filter_map(|r| r.object_name().map(<[u8]>::to_vec))
            .collect();
        let at = names.iter().position(|n| n == SETTINGS).unwrap();
        assert_eq!(names[at + 1], QUIT);
        assert_eq!(joined.len(), whole.len());
    }

    #[test]
    fn the_titles_pause_list_takes_the_row() {
        let Ok(path) = std::env::var("LARP_PAUSE_LIST_RBF") else {
            return;
        };
        let before = std::fs::read(path).unwrap();
        let after = with_row(&before).expect("the row fits");
        assert_eq!(after.len(), before.len());
        let names: Vec<_> = rows(&after)
            .iter()
            .filter_map(|r| r.object_name().map(<[u8]>::to_vec))
            .collect();
        let at = names.iter().position(|n| n == SETTINGS).unwrap();
        assert_eq!(names[at + 1], QUIT);
    }
}
