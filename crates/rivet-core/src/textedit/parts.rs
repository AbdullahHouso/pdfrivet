//! The streams a page is drawn from: its own content, and the groups it draws
//! (form XObjects), which hold text too: headers and page numbers added by
//! other programs, artwork, pages placed on pages.
//!
//! A group can be drawn from many places. Changing its text on one page must
//! not change the others, so a shared group is copied first.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::content::{self, Op, Operand};
use super::pdffont::PageFont;
use super::{invalid, name};
use crate::hiddentext::add_to_resources;
use crate::{Error, ErrorCode, Result};

pub(super) type Fonts = HashMap<Vec<u8>, std::result::Result<PageFont, &'static str>>;

/// One stream of content a page draws.
pub(super) struct Part {
    /// The page, or the group's stream.
    pub id: ObjectId,
    pub content: Vec<u8>,
    pub ops: Vec<Op>,
    pub fonts: Fonts,
    /// The part that draws this group, and with which operator.
    pub parent: Option<(usize, usize)>,
}

/// What a `Do` operator draws.
pub(super) enum Drawn {
    Group { id: ObjectId, matrix: [f32; 6] },
    Picture,
}

impl Part {
    pub fn page(doc: &Document, id: ObjectId) -> Self {
        let content = doc.get_page_content(id);
        Self {
            id,
            ops: content::parse(&content),
            content,
            fonts: fonts(doc, resources(doc, id)),
            parent: None,
        }
    }

    /// The group `id`, drawn by operator `op` of `parts[parent]`.
    pub fn group(doc: &Document, parts: &[Part], id: ObjectId, parent: (usize, usize)) -> Self {
        let content = doc
            .get_object(id)
            .and_then(Object::as_stream)
            .and_then(Stream::get_plain_content)
            .unwrap_or_default();
        Self {
            id,
            ops: content::parse(&content),
            content,
            fonts: fonts(
                doc,
                resources(doc, id).or_else(|| inherited(doc, parts, parent.0)),
            ),
            parent: Some(parent),
        }
    }
}

/// What `op`, a `Do` of `parts[part]`, draws.
pub(super) fn drawn(doc: &Document, parts: &[Part], part: usize, op: &Op) -> Drawn {
    let find = || {
        let Some(Operand::Name(name)) = op.args.first() else {
            return None;
        };
        let groups = inherited(doc, parts, part)?
            .get_deref(b"XObject", doc)
            .ok()?;
        let id = groups.as_dict().ok()?.get(name).ok()?.as_reference().ok()?;
        let dict = &doc.get_object(id).ok()?.as_stream().ok()?.dict;
        if dict.get_deref(b"Subtype", doc).ok()?.as_name().ok()? != b"Form" {
            return None;
        }
        let mut matrix = super::lines::IDENTITY;
        if let Ok(Object::Array(numbers)) = dict.get_deref(b"Matrix", doc) {
            for (slot, n) in matrix.iter_mut().zip(numbers) {
                *slot = doc.dereference(n).ok()?.1.as_float().ok()?;
            }
        }
        Some(Drawn::Group { id, matrix })
    };
    find().unwrap_or(Drawn::Picture)
}

/// The dictionary `id`, or that of the stream `id` (lopdf tells them apart).
fn dictionary(doc: &Document, id: ObjectId) -> Option<&Dictionary> {
    match doc.get_object(id).ok()? {
        Object::Dictionary(dict) => Some(dict),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

/// The resources named by a page (or the pages above it) or a group.
fn resources(doc: &Document, id: ObjectId) -> Option<&Dictionary> {
    let mut node = dictionary(doc, id)?;
    for _ in 0..64 {
        if let Ok(found) = node.get_deref(b"Resources", doc) {
            return found.as_dict().ok();
        }
        let parent = node.get(b"Parent").ok()?.as_reference().ok()?;
        node = doc.get_dictionary(parent).ok()?;
    }
    None
}

/// The resources `parts[part]` draws with: a group without its own uses those
/// of what draws it.
fn inherited<'d>(doc: &'d Document, parts: &[Part], mut part: usize) -> Option<&'d Dictionary> {
    loop {
        if let Some(found) = resources(doc, parts[part].id) {
            return Some(found);
        }
        part = parts[part].parent?.0;
    }
}

fn fonts(doc: &Document, resources: Option<&Dictionary>) -> Fonts {
    let Some(Ok(Object::Dictionary(fonts))) = resources.map(|r| r.get_deref(b"Font", doc)) else {
        return Fonts::new();
    };
    fonts
        .iter()
        .filter_map(|(name, font)| {
            let font = doc.dereference(font).ok()?.1.as_dict().ok()?;
            Some((name.clone(), PageFont::read(doc, font)))
        })
        .collect()
}

/// Gives `parts[part]` the content `content`, with `fonts` added to its
/// resources, for the page alone: what other pages share stays as it is.
pub(super) fn store(
    doc: &mut Document,
    parts: &[Part],
    mut part: usize,
    mut content: Vec<u8>,
    fonts: Vec<(String, ObjectId)>,
) -> Result<()> {
    let broken = || {
        Error::new(
            ErrorCode::InvalidPdf,
            "the page's resources can't be changed",
        )
    };
    let uses = references(doc);
    let mut kind: &[u8] = b"Font";
    let mut added = fonts;
    loop {
        let Some((parent, op)) = parts[part].parent else {
            let page = parts[part].id;
            for (name, object) in &added {
                add_to_resources(doc, page, kind, name, *object).ok_or_else(broken)?;
            }
            let mut stream = Stream::new(Dictionary::new(), content);
            let _ = stream.compress(); // Left as it is when it doesn't get smaller.
            let stream = doc.add_object(stream);
            doc.get_dictionary_mut(page)
                .map_err(invalid)?
                .set("Contents", stream);
            return Ok(());
        };

        let own = only_here(doc, parts, part, &uses);
        let mut stream = doc
            .get_object(parts[part].id)
            .and_then(Object::as_stream)
            .map_err(invalid)?
            .clone();
        stream.set_plain_content(content);
        let _ = stream.compress();
        if stream.dict.get(b"Resources").is_err()
            && let Some(found) = inherited(doc, parts, parent)
        {
            stream.dict.set("Resources", found.clone());
        }
        let id = if own {
            doc.set_object(parts[part].id, stream);
            parts[part].id
        } else {
            doc.add_object(stream)
        };
        for (name, object) in &added {
            add_to_resources(doc, id, kind, name, *object).ok_or_else(broken)?;
        }
        if own {
            return Ok(());
        }

        // What draws the group has to draw the copy instead.
        let taken: HashSet<Vec<u8>> = inherited(doc, parts, parent)
            .and_then(|r| r.get_deref(b"XObject", doc).ok()?.as_dict().ok())
            .map(|d| d.iter().map(|(name, _)| name.clone()).collect())
            .unwrap_or_default();
        let copy = (0..)
            .map(|i| format!("RivetX{i}"))
            .find(|n| !taken.contains(n.as_bytes()))
            .expect("endless");
        let above = &parts[parent];
        content = above.content.clone();
        let call = format!("\n{} Do", name(copy.as_bytes()));
        content.splice(above.ops[op].range.clone(), call.into_bytes());
        added = vec![(copy, id)];
        kind = b"XObject";
        part = parent;
    }
}

/// How many times each object is pointed to.
fn references(doc: &Document) -> HashMap<ObjectId, usize> {
    fn count(object: &Object, uses: &mut HashMap<ObjectId, usize>) {
        match object {
            Object::Reference(id) => *uses.entry(*id).or_default() += 1,
            Object::Array(items) => items.iter().for_each(|o| count(o, uses)),
            Object::Dictionary(dict) => dict.iter().for_each(|(_, o)| count(o, uses)),
            Object::Stream(stream) => stream.dict.iter().for_each(|(_, o)| count(o, uses)),
            _ => {}
        }
    }
    let mut uses = HashMap::new();
    doc.objects.values().for_each(|o| count(o, &mut uses));
    uses
}

/// Whether the group `parts[part]` is drawn once in the whole file, so it can
/// be changed where it is.
fn only_here(doc: &Document, parts: &[Part], part: usize, uses: &HashMap<ObjectId, usize>) -> bool {
    let Some((parent, op)) = parts[part].parent else {
        return true;
    };
    let above = &parts[parent];
    let call = &above.ops[op];
    let once = |id: ObjectId| uses.get(&id) == Some(&1);
    let calls = above
        .ops
        .iter()
        .filter(|o| o.name == b"Do" && o.args == call.args)
        .count();
    // The dictionaries on the way to it may be shared with other pages.
    let private = || {
        let holder = dictionary(doc, above.id)?;
        let resources = holder.get(b"Resources").ok()?;
        let groups = holder
            .get_deref(b"Resources", doc)
            .ok()?
            .as_dict()
            .ok()?
            .get(b"XObject")
            .ok()?;
        let own = |o: &Object| o.as_reference().map_or(true, once);
        Some(own(resources) && own(groups))
    };
    calls == 1
        && once(parts[part].id)
        && private().unwrap_or(false)
        && only_here(doc, parts, parent, uses)
}
