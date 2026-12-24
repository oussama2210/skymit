//! Chooses which elements the agent gets to see. Has no Windows calls.

use std::cmp::Reverse;
use std::collections::HashMap;

use skymitt_core::{Element, ElementId, ElementState, PrivateText, Role, ScreenRect};

/// A busy page shows about 250 things at once. If some are left out, nobody can
/// say that something is not there.
pub(crate) const MAX_ELEMENTS: usize = 400;

/// So many places are kept for the text of a page, if it has that much.
const PAGE_TEXTS: usize = 150;

/// One element as the app reported it, in reading order.
#[derive(Debug, Clone)]
pub(crate) struct Node {
    /// Position of the parent in the same list.
    pub parent: Option<usize>,
    pub role: Role,
    /// Plain text, such as a label.
    pub is_text: bool,
    /// A page or document that can only be read.
    pub is_page: bool,
    pub name: String,
    pub bounds: ScreenRect,
    pub state: ElementState,
}

#[derive(Debug)]
pub(crate) struct Selection {
    pub elements: Vec<Element>,
    /// Where each element is in the list of nodes.
    pub positions: Vec<usize>,
    /// Some elements had to be left out.
    pub truncated: bool,
}

/// Whether the user works in a large area that shows nothing we can read. A
/// browser is like this while it loads a page. Apps that draw everything
/// themselves are always like this.
pub(crate) fn is_focus_unread(nodes: &[Node]) -> bool {
    let area = |r: ScreenRect| u64::from(r.width) * u64::from(r.height);
    let end = |from: i32, size: u32| i64::from(from) + i64::from(size);
    let is_inside = |a: ScreenRect, b: ScreenRect| {
        a.left >= b.left
            && a.top >= b.top
            && end(a.left, a.width) <= end(b.left, b.width)
            && end(a.top, a.height) <= end(b.top, b.height)
    };
    let Some(i) = nodes.iter().position(|n| n.state.focused) else {
        return false;
    };
    let (window, focus) = (&nodes[0], &nodes[i]);
    let shows = |n: &Node| !n.name.trim().is_empty() && area(n.bounds) > 0;
    let is_empty = || match focus.parent {
        // What is inside an element follows it directly. A hint that lies above
        // it does not belong to it.
        Some(_) => !nodes[i + 1..]
            .iter()
            .take_while(|n| n.parent.is_some_and(|p| p >= i))
            .any(shows),
        // Nobody knows what belongs to it, only where it is.
        None => !nodes
            .iter()
            .any(|n| shows(n) && is_inside(n.bounds, focus.bounds)),
    };
    focus.role == Role::Other
        && !focus.is_text
        && focus.name.trim().is_empty()
        && area(focus.bounds) * 4 >= area(window.bounds)
        && is_empty()
}

/// Picks the useful elements. The first one gets the id 1.
pub(crate) fn select(nodes: &[Node]) -> Selection {
    let in_page = in_page(nodes);
    let mut kept: Vec<usize> = (0..nodes.len()).filter(|&i| is_useful(nodes, i)).collect();
    let sentences = join_sentences(nodes, &in_page, &mut kept);
    let truncated = kept.len() > MAX_ELEMENTS;
    if truncated {
        // The longest texts of a page are what it is about.
        let length = |i: &usize| sentences.get(i).unwrap_or(&nodes[*i].name).len();
        let mut texts: Vec<usize> = kept
            .iter()
            .copied()
            .filter(|&i| nodes[i].is_text && in_page[i])
            .collect();
        texts.sort_by_key(|i| Reverse(length(i)));
        texts.truncate(PAGE_TEXTS);
        // The focus decides where typing goes, so it is never left out. Then
        // come fields, the app's own controls, things to click in a page, and
        // other text only if there is room.
        kept.sort_by_key(|&i| match &nodes[i] {
            n if n.state.focused => 0,
            n if is_field(n) => 1,
            _ if texts.contains(&i) => 2,
            n if !n.is_text && !in_page[i] => 3,
            n if !n.is_text => 4,
            _ => 5,
        });
        kept.truncate(MAX_ELEMENTS);
        kept.sort_unstable();
    }
    let elements = kept
        .iter()
        .zip(1..)
        .map(|(&i, id)| {
            let node = &nodes[i];
            Element {
                id: ElementId(id),
                role: node.role,
                name: PrivateText::new(sentences.get(&i).unwrap_or(&node.name).as_str()),
                bounds: node.bounds,
                state: node.state,
            }
        })
        .collect();
    Selection {
        elements,
        positions: kept,
        truncated,
    }
}

fn is_useful(nodes: &[Node], i: usize) -> bool {
    let node = &nodes[i];
    if node.state.focused {
        return true;
    }
    if node.bounds.width == 0 || node.bounds.height == 0 {
        return false;
    }
    if node.is_text {
        return !node.name.trim().is_empty() && !repeats_an_element(nodes, i);
    }
    // In a page, a list item often is only the box around a link.
    let is_box = node.role == Role::ListItem
        && nodes
            .get(i + 1)
            .is_some_and(|n| n.parent == Some(i) && n.role == Role::Link && n.name == node.name);
    let is_nameless_item = node.role == Role::ListItem && node.name.trim().is_empty();
    node.role != Role::Other && !is_box && !is_nameless_item
}

/// A button's label often comes again as text inside the button. A heading also
/// has its text inside, but the heading itself is not kept.
fn repeats_an_element(nodes: &[Node], i: usize) -> bool {
    let mut around = nodes[i].parent;
    while let Some(p) = around.filter(|&p| nodes[p].name == nodes[i].name) {
        if nodes[p].role != Role::Other {
            return true;
        }
        around = nodes[p].parent;
    }
    false
}

fn is_field(node: &Node) -> bool {
    matches!(node.role, Role::Edit | Role::Document | Role::ComboBox)
}

/// Whether each node is inside a page. Parents come before their children.
fn in_page(nodes: &[Node]) -> Vec<bool> {
    let mut inside: Vec<bool> = Vec::with_capacity(nodes.len());
    for node in nodes {
        let is_inside = node
            .parent
            .is_some_and(|p| nodes[p].is_page || inside.get(p).copied().unwrap_or(false));
        inside.push(is_inside);
    }
    inside
}

/// A page gives a sentence in pieces, cut at every link and bold word. Puts the
/// whole sentence into the first piece and takes the others out of `kept`. The
/// links stay, so that they can be clicked.
fn join_sentences(
    nodes: &[Node],
    in_page: &[bool],
    kept: &mut Vec<usize>,
) -> HashMap<usize, String> {
    let mut sentences: HashMap<usize, String> = HashMap::new();
    let mut joined = Vec::new();
    // For each parent: the first text of the sentence, and the last piece.
    let mut open: HashMap<Option<usize>, (Option<usize>, String, usize)> = HashMap::new();
    for &i in kept.iter().filter(|&&i| in_page[i]) {
        let node = &nodes[i];
        if !node.is_text && node.role != Role::Link {
            open.remove(&node.parent);
            continue;
        }
        let goes_on = open
            .get(&node.parent)
            .is_some_and(|(_, _, last)| is_same_line(nodes[*last].bounds, node.bounds));
        if !goes_on {
            open.remove(&node.parent);
        }
        let (first, words, last) = open
            .entry(node.parent)
            .or_insert_with(|| (None, String::new(), i));
        words.push_str(&node.name);
        *last = i;
        match first {
            None if node.is_text => *first = Some(i),
            Some(_) if node.is_text => joined.push(i),
            _ => {}
        }
        if let Some(first) = first
            && *words != nodes[*first].name
        {
            sentences.insert(*first, words.clone());
        }
    }
    kept.retain(|i| !joined.contains(i));
    sentences
}

/// Whether the second begins on a line where the first one ends.
fn is_same_line(first: ScreenRect, second: ScreenRect) -> bool {
    let end = |r: ScreenRect| i64::from(r.top) + i64::from(r.height);
    i64::from(second.top) < end(first) && i64::from(first.top) < end(second)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: Role, name: &str) -> Node {
        Node {
            parent: None,
            role,
            is_text: false,
            is_page: false,
            name: name.into(),
            bounds: ScreenRect {
                left: 0,
                top: 0,
                width: 10,
                height: 10,
            },
            state: ElementState {
                enabled: true,
                focused: false,
                is_password: false,
                on: None,
            },
        }
    }

    fn text(name: &str, parent: Option<usize>) -> Node {
        Node {
            parent,
            is_text: true,
            ..node(Role::Other, name)
        }
    }

    fn names(nodes: &[Node]) -> Vec<String> {
        select(nodes)
            .elements
            .iter()
            .map(|e| e.name.expose().into())
            .collect()
    }

    #[test]
    fn a_page_that_is_still_loading_is_noticed() {
        let area = |top, height| ScreenRect {
            left: 0,
            top,
            width: 100,
            height,
        };
        let mut window = node(Role::Other, "Browser");
        window.bounds = area(0, 100);
        let mut tab = node(Role::Tab, "Page");
        tab.bounds = area(0, 10);
        let mut page = node(Role::Other, "");
        page.bounds = area(20, 80);
        page.state.focused = true;
        let mut words = node(Role::Other, "Hello");
        words.bounds = area(30, 10);

        let mut nodes = vec![window, tab, page];
        assert!(is_focus_unread(&nodes));
        nodes.push(words);
        assert!(!is_focus_unread(&nodes), "it shows something");
        nodes[2].parent = Some(0);
        assert!(is_focus_unread(&nodes), "a hint lies above it");
        nodes[3].parent = Some(2);
        assert!(!is_focus_unread(&nodes), "it shows something");
        nodes.pop();
        nodes[2].bounds = area(20, 10);
        assert!(!is_focus_unread(&nodes), "a small box may be empty");
        nodes[2].bounds = area(20, 80);
        nodes[2].role = Role::Edit;
        assert!(!is_focus_unread(&nodes), "an empty text field is normal");
        nodes[2].state.focused = false;
        assert!(!is_focus_unread(&nodes));
    }

    #[test]
    fn keeps_what_can_be_used_or_read() {
        let mut hidden = node(Role::Button, "hidden");
        hidden.bounds.width = 0;
        let mut focused_pane = node(Role::Other, "focused pane");
        focused_pane.state.focused = true;
        focused_pane.bounds.width = 0;
        let nodes = [
            node(Role::Other, "pane"),
            node(Role::Button, "Save"),
            text("Save", Some(1)),
            text("Ctrl+S", Some(1)),
            text("  ", None),
            node(Role::Button, ""),
            hidden,
            focused_pane,
        ];
        assert_eq!(names(&nodes), ["Save", "Ctrl+S", "", "focused pane"]);
        let found = select(&nodes);
        assert!(!found.truncated);
        let ids: Vec<_> = found.elements.iter().map(|e| e.id.0).collect();
        assert_eq!(ids, [1, 2, 3, 4]);
        assert_eq!(found.positions, [1, 3, 5, 7]);
    }

    /// A page with a sentence, a list with a link, and a title below.
    fn page() -> Vec<Node> {
        let mut page = node(Role::Other, "page");
        page.is_page = true;
        let paragraph = Node {
            parent: Some(0),
            ..node(Role::Other, "paragraph")
        };
        let mut nodes = vec![page, paragraph];
        for name in ["A ", "mouse", " is a "] {
            nodes.push(text(name, Some(1)));
        }
        nodes.push(Node {
            parent: Some(1),
            ..node(Role::Link, "pointing device")
        });
        nodes.push(text(".", Some(1)));
        nodes.push(Node {
            parent: Some(0),
            ..node(Role::ListItem, "History")
        });
        nodes.push(Node {
            parent: Some(7),
            ..node(Role::Link, "History")
        });
        let mut title = text("Types", Some(1));
        title.bounds.top = 50;
        nodes.push(title);
        nodes
    }

    #[test]
    fn a_page_gives_whole_sentences_and_no_doubles() {
        let nodes = page();
        let expected = [
            "A mouse is a pointing device.",
            "pointing device",
            "History",
            "Types",
        ];
        assert_eq!(names(&nodes), expected);
        // The place of the first piece, so that scrolling over it works.
        assert_eq!(select(&nodes).positions, [2, 5, 8, 9]);
    }

    #[test]
    fn a_heading_stays_and_a_button_label_does_not_come_twice() {
        let inside = |name: &str, parent| Node {
            parent: Some(parent),
            ..node(Role::Other, name)
        };
        let nodes = [
            node(Role::Other, "page"),
            inside("Biology", 0),
            text("Biology", Some(1)),
            node(Role::Button, "Save"),
            inside("Save", 3),
            text("Save", Some(4)),
        ];
        assert_eq!(names(&nodes), ["Biology", "Save"]);
    }

    #[test]
    fn labels_outside_a_page_are_never_joined() {
        let nodes = [text("Title", None), text("Notes", None)];
        assert_eq!(names(&nodes), ["Title", "Notes"]);
    }

    #[test]
    fn a_full_page_keeps_its_text_and_the_controls_of_the_app() {
        let mut nodes = page();
        let link = |i| Node {
            parent: Some(0),
            ..node(Role::Link, &format!("link {i}"))
        };
        nodes.extend((0..MAX_ELEMENTS).map(link));
        nodes.push(node(Role::Button, "Reload"));
        nodes.push(node(Role::Edit, "Address bar"));
        let names = names(&nodes);
        assert_eq!(names.len(), MAX_ELEMENTS);
        for name in [
            "A mouse is a pointing device.",
            "Types",
            "Reload",
            "Address bar",
        ] {
            assert!(names.iter().any(|n| n == name), "{name}");
        }
    }

    #[test]
    fn a_full_list_drops_text_first_and_never_the_focus() {
        let mut nodes: Vec<_> = (0..100).map(|i| text(&format!("t{i}"), None)).collect();
        nodes.extend((0..MAX_ELEMENTS).map(|i| node(Role::Button, &format!("b{i}"))));
        let mut password = node(Role::Edit, "focus");
        password.state.focused = true;
        password.state.is_password = true;
        nodes.push(password);

        let Selection {
            elements,
            truncated,
            ..
        } = select(&nodes);
        assert!(truncated);
        assert_eq!(elements.len(), MAX_ELEMENTS);
        assert!(elements.iter().all(|e| !e.name.expose().starts_with('t')));
        let last = elements.last().expect("not empty");
        assert!(last.state.focused && last.state.is_password);
        assert_eq!(elements[0].name.expose(), "b0", "keeps the reading order");
    }
}
