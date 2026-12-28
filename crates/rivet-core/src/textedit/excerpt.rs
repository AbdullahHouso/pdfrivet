//! One page of a file, with what it draws with, taken out to be changed and
//! put back as an incremental update. Reading and writing the whole of a big
//! file for a word on one page would take seconds.

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::incremental::Pdf;

pub(super) struct Excerpt<'a> {
    file: Pdf<'a>,
    pub doc: Document,
    pub page: ObjectId,
    /// The objects as they are in the file.
    before: BTreeMap<ObjectId, Object>,
}

impl<'a> Excerpt<'a> {
    /// `None` when the file's structure is unusual (or it's encrypted).
    pub fn read(bytes: &'a [u8], index: u32) -> Option<Self> {
        let file = Pdf::read(bytes).ok()?;
        if file.trailer.has(b"Encrypt") {
            return None;
        }
        let page = find_page(&file, index)?;
        let mut doc = Document::new();
        doc.max_id = file.next_number() - 1;

        let mut wanted = Vec::new();
        let mut node = page;
        // The pages above it in the tree say what it doesn't.
        for _ in 0..64 {
            let dict = file.object(node.0)?.as_dict().ok()?.clone();
            for key in [&b"Contents"[..], b"Resources", b"MediaBox", b"CropBox"] {
                wanted.extend(dict.get(key).ok().map(references).into_iter().flatten());
            }
            let parent = dict.get(b"Parent").and_then(Object::as_reference).ok();
            doc.objects.insert(node, Object::Dictionary(dict));
            match parent {
                Some(parent) if !doc.objects.contains_key(&parent) => node = parent,
                _ => break,
            }
        }
        while let Some(id) = wanted.pop() {
            if doc.objects.contains_key(&id) {
                continue;
            }
            // (Files point to objects they don't have; that means nothing.)
            let object = file.object(id.0).unwrap_or(Object::Null);
            wanted.extend(references(&object));
            doc.objects.insert(id, object);
        }
        Some(Self {
            file,
            page,
            before: doc.objects.clone(),
            doc,
        })
    }

    /// The file with the changes made to `doc` at its end.
    pub fn write(self) -> Vec<u8> {
        let changed: Vec<(ObjectId, Object)> = self
            .doc
            .objects
            .into_iter()
            .filter(|(id, object)| self.before.get(id) != Some(object))
            .collect();
        self.file.append(&changed, None)
    }
}

/// What an object points to, except up the page tree and to other pages.
fn references(object: &Object) -> Vec<ObjectId> {
    fn collect(object: &Object, out: &mut Vec<ObjectId>) {
        let mut entries = |dict: &Dictionary| {
            for (key, value) in dict.iter() {
                if !matches!(key.as_slice(), b"Parent" | b"P" | b"Pg") {
                    collect(value, out);
                }
            }
        };
        match object {
            Object::Reference(id) => out.push(*id),
            Object::Array(items) => items.iter().for_each(|o| collect(o, out)),
            Object::Dictionary(dict) => entries(dict),
            Object::Stream(stream) => entries(&stream.dict),
            _ => {}
        }
    }
    let mut out = Vec::new();
    collect(object, &mut out);
    out
}

/// Page `index` in the page tree, passing over branches by their page count.
fn find_page(file: &Pdf, index: u32) -> Option<ObjectId> {
    let root = file.resolve(file.trailer.get(b"Root").ok()?)?;
    let mut node = root
        .as_dict()
        .ok()?
        .get(b"Pages")
        .ok()?
        .as_reference()
        .ok()?;
    let mut left = i64::from(index);
    'down: for _ in 0..64 {
        let dict = file.object(node.0)?;
        let kids = file.resolve(dict.as_dict().ok()?.get(b"Kids").ok()?)?;
        for kid in kids.as_array().ok()? {
            let kid = kid.as_reference().ok()?;
            let object = file.object(kid.0)?;
            let dict = object.as_dict().ok()?;
            if !dict.has(b"Kids") {
                if left == 0 {
                    return Some(kid);
                }
                left -= 1;
                continue;
            }
            let count = file.resolve(dict.get(b"Count").ok()?)?.as_i64().ok()?;
            if left < count {
                node = kid;
                continue 'down;
            }
            left -= count;
        }
        return None;
    }
    None
}
