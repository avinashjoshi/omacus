//! A local library document.
//!
//! Pages are lists of `{id, text}` lines. The same line changed two ways stays
//! as two choices until someone picks one. A number is never merged character
//! by character. Two libraries that were never the same document are kept side
//! by side. Nothing here opens a socket.

use std::collections::{HashMap, HashSet};

mod state;

pub use state::{merge_vaults, note_structural, present_vault};

use automerge::transaction::Transactable;
use automerge::{AutoCommit, ChangeHash, ObjType, ROOT, ReadDoc, ScalarValue, Value};
use sha2::{Digest, Sha256};

/// Every library belongs to this vault until a person has more than one.
pub const VAULT_ID: &str = "personal";

/// A folder may contain another folder. Anything deeper is refused.
pub const MAX_FOLDER_DEPTH: usize = 2;

const LOCK_PREFIX: &str = "OMACUS-LOCK/";

/// One line that was edited two ways.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineConflict {
    pub page_id: String,
    pub line_id: String,
    pub ours: String,
    pub theirs: String,
}

/// A folder as a parent pointer. `parent` is another folder, or the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
}

/// What to store when a library is first built from pages that already exist.
#[derive(Clone, Debug)]
pub struct FolderSeed {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceLine {
    index: usize,
    exid: automerge::ObjId,
    id: String,
    text: String,
}

#[cfg(test)]
thread_local! {
    static LINE_REFS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ID_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece<'a> {
    Keep {
        line: Option<&'a SourceLine>,
        text: String,
    },
    Conflict {
        line: Option<&'a SourceLine>,
        ours: String,
        theirs: String,
    },
}

/// The library document. The bytes from [`Library::save`] are the source of
/// truth; page files are a snapshot written out from it.
pub struct Library {
    doc: AutoCommit,
}

impl Library {
    pub fn new() -> Self {
        let mut doc = AutoCommit::new();
        let actor = doc.get_actor().to_string();
        let _ = doc.put(ROOT, "doc", actor.as_str());
        let _ = doc.put(ROOT, "vault", VAULT_ID);
        let _ = doc.put_object(ROOT, "pages", ObjType::List);
        let _ = doc.put_object(ROOT, "folders", ObjType::List);
        let _ = doc.put_object(ROOT, "places", ObjType::Map);
        let _ = doc.put(ROOT, "next", 1_i64);
        doc.commit();
        Self { doc }
    }

    pub fn load(bytes: &[u8]) -> Result<Self, String> {
        let doc = AutoCommit::load(bytes).map_err(|e| e.to_string())?;
        let mut lib = Self { doc };
        lib.ensure_root();
        lib.break_folder_problems();
        Ok(lib)
    }

    /// Open a complete local save without turning empty or unrelated Automerge
    /// data into a new notebook through `ensure_root`.
    pub fn load_saved(bytes: &[u8]) -> Result<Self, String> {
        let doc = AutoCommit::load(bytes).map_err(|e| e.to_string())?;
        let lib = Self { doc };
        if lib.root_str("doc").is_none()
            || lib.root_str("vault").as_deref() != Some(VAULT_ID)
            || !matches!(
                lib.doc.get(ROOT, "pages"),
                Ok(Some((Value::Object(ObjType::List), _)))
            )
        {
            return Err("Not an Omacus library".into());
        }
        Ok(lib)
    }

    pub fn save(&mut self) -> Vec<u8> {
        self.doc.save()
    }

    pub fn doc_id(&self) -> String {
        self.root_str("doc")
            .unwrap_or_else(|| self.doc.get_actor().to_string())
    }

    pub fn vault(&self) -> String {
        self.root_str("vault")
            .unwrap_or_else(|| VAULT_ID.to_string())
    }

    /// Heads after the changes so far, so an older line can still be read.
    pub fn heads(&mut self) -> Vec<ChangeHash> {
        self.doc.commit();
        self.doc.get_heads()
    }

    /// The page the first time it was saved. Later edits do not move this.
    pub fn page_origin(&mut self, page_id: &str) -> Option<String> {
        self.doc.commit();
        let hashes: Vec<ChangeHash> = self
            .doc
            .get_changes(&[])
            .into_iter()
            .map(|change| change.hash())
            .collect();
        for hash in hashes {
            let head = [hash];
            if self.written_at(page_id, &head).is_some() {
                return self.page_text_at(page_id, &head);
            }
        }
        self.snapshot(page_id)
    }

    /// The page as it was at `heads`. Missing pages return `None`.
    pub fn page_text_at(&mut self, page_id: &str, heads: &[ChangeHash]) -> Option<String> {
        self.doc.commit();
        let pages = self.child(&ROOT, "pages")?;
        let n = self.doc.length_at(&pages, heads);
        for i in 0..n {
            let (_, page) = self.doc.get_at(&pages, i, heads).ok().flatten()?;
            if self.str_at_heads(&page, "id", heads).as_deref() != Some(page_id) {
                continue;
            }
            if bool_at_heads(&self.doc, &page, "sealed", heads) {
                return self.str_at_heads(&page, "body", heads);
            }
            let lines = object_at(&self.doc, &page, "lines", heads)?;
            let ln = self.doc.length_at(&lines, heads);
            let mut parts = Vec::with_capacity(ln);
            for j in 0..ln {
                let (_, line) = self.doc.get_at(&lines, j, heads).ok().flatten()?;
                parts.push(self.str_at_heads(&line, "text", heads).unwrap_or_default());
            }
            return Some(parts.join("\n"));
        }
        None
    }

    pub fn page_ids(&self) -> Vec<String> {
        let Some(pages) = self.child(&ROOT, "pages") else {
            return Vec::new();
        };
        let n = self.doc.length(&pages);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let Some((_, page)) = self.doc.get(&pages, i).ok().flatten() else {
                continue;
            };
            if let Some(id) = self.str_at(&page, "id") {
                out.push(id);
            }
        }
        out
    }

    /// Current text only. Deleted lines are not part of this.
    pub fn snapshot(&self, page_id: &str) -> Option<String> {
        let (_, page) = self.find_page(page_id)?;
        if self.bool_at(&page, "sealed") {
            return self.str_at(&page, "body");
        }
        let lines = self.child(&page, "lines")?;
        let n = self.doc.length(&lines);
        let mut parts = Vec::with_capacity(n);
        for i in 0..n {
            let Some((_, line)) = self.doc.get(&lines, i).ok().flatten() else {
                continue;
            };
            parts.push(self.str_at(&line, "text").unwrap_or_default());
        }
        Some(parts.join("\n"))
    }

    pub fn written_hash(&self, page_id: &str) -> Option<String> {
        let (_, page) = self.find_page(page_id)?;
        self.str_at(&page, "written")
    }

    pub fn written_hashes(&self) -> HashMap<String, Option<String>> {
        let Some(pages) = self.child(&ROOT, "pages") else {
            return HashMap::new();
        };
        let n = self.doc.length(&pages);
        let mut hashes = HashMap::with_capacity(n);
        for i in 0..n {
            let Some((_, page)) = self.doc.get(&pages, i).ok().flatten() else {
                break;
            };
            if let Some(id) = self.str_at(&page, "id") {
                hashes
                    .entry(id)
                    .or_insert_with(|| self.str_at(&page, "written"));
            }
        }
        hashes
    }

    pub fn note_written(&mut self, page_id: &str, body: &str) {
        self.doc.commit();
        let Some((_, page)) = self.find_page(page_id) else {
            return;
        };
        let _ = self.doc.put(&page, "written", content_hash(body).as_str());
        self.doc.commit();
    }

    /// Fold `local` and an optional on-disk copy into the page.
    ///
    /// The lines already stored are the last snapshot. A line changed on only
    /// one side is kept. The same line changed on both sides becomes a conflict
    /// and the page keeps `local` until [`Library::pick`].
    pub fn reconcile(
        &mut self,
        page_id: &str,
        local: &str,
        disk: Option<&str>,
    ) -> Vec<LineConflict> {
        self.doc.commit();
        if is_sealed(local) || disk.is_some_and(is_sealed) {
            return self.reconcile_sealed(page_id, local, disk);
        }
        let base = self.base_lines(page_id);
        let ours = split_lines(local);
        let pieces = if let Some(disk) = disk {
            merge_pieces(&base, &ours, &split_lines(disk))
        } else {
            let base_text: Vec<String> = base.iter().map(|l| l.text.clone()).collect();
            merge_pieces(&base, &ours, &base_text)
        };
        self.install(page_id, &pieces)
    }

    pub fn conflicts(&self) -> Vec<LineConflict> {
        let mut out = Vec::new();
        for (id, page) in self.conflict_pages() {
            for (line_id, ours, theirs) in self.read_conflicts(&page) {
                out.push(LineConflict {
                    page_id: id.clone(),
                    line_id,
                    ours,
                    theirs,
                });
            }
        }
        out
    }

    /// `theirs` chooses the other copy. Otherwise the line stays as it is.
    pub fn pick(&mut self, page_id: &str, line_id: &str, theirs: bool) -> bool {
        self.doc.commit();
        let Some((_, page)) = self.find_page(page_id) else {
            return false;
        };
        let mut pending = self.read_conflicts(&page);
        let Some(at) = pending.iter().position(|(id, _, _)| id == line_id) else {
            return false;
        };
        let (_, ours, other) = pending.remove(at);
        let chosen = if theirs { &other } else { &ours };
        if line_id == "body" || self.bool_at(&page, "sealed") {
            let _ = self.doc.put(&page, "body", chosen.as_str());
            let _ = self.doc.put(&page, "sealed", true);
        } else {
            let Some(lines) = self.child(&page, "lines") else {
                return false;
            };
            let mut matches = self
                .doc
                .list_range(&lines, ..)
                .map(|item| item.id())
                .filter(|line| {
                    self.str_at(line, "id").as_deref() == Some(line_id)
                        && self.all_str(line, "text").contains(&ours)
                });
            let Some(line) = matches.next() else {
                return false;
            };
            if matches.next().is_some() || self.doc.put(&line, "text", chosen.as_str()).is_err() {
                return false;
            }
        }
        self.write_conflicts(&page, &pending);
        self.doc.commit();
        true
    }

    pub fn remove_page(&mut self, page_id: &str) -> bool {
        self.doc.commit();
        let Some((idx, _)) = self.find_page(page_id) else {
            return false;
        };
        let Some(pages) = self.child(&ROOT, "pages") else {
            return false;
        };
        if self.doc.delete(&pages, idx).is_err() {
            return false;
        }
        self.doc.commit();
        true
    }

    pub fn folders(&self) -> Vec<Folder> {
        let Some(list) = self.child(&ROOT, "folders") else {
            return Vec::new();
        };
        let n = self.doc.length(&list);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let Some((_, folder)) = self.doc.get(&list, i).ok().flatten() else {
                continue;
            };
            let Some(id) = self.str_at(&folder, "id") else {
                continue;
            };
            out.push(Folder {
                id,
                name: self.str_at(&folder, "name").unwrap_or_default(),
                parent: self.str_at(&folder, "parent"),
            });
        }
        out
    }

    pub fn parent_of(&self, id: &str) -> Option<String> {
        self.folders()
            .into_iter()
            .find(|f| f.id == id)
            .and_then(|f| f.parent)
    }

    /// Point `id` at `parent`. A loop is broken by clearing the pointer.
    /// A folder nested deeper than [`MAX_FOLDER_DEPTH`] is left where it was.
    pub fn set_parent(&mut self, id: &str, parent: Option<&str>) -> bool {
        self.doc.commit();
        if self.find_folder(id).is_none() {
            return false;
        }
        let Some(parent) = parent else {
            self.write_parent(id, None);
            return true;
        };
        if parent == id || self.find_folder(parent).is_none() || self.chain_contains(parent, id) {
            self.write_parent(id, None);
            return false;
        }
        if self.depth_of(parent) + 1 > MAX_FOLDER_DEPTH {
            return false;
        }
        self.write_parent(id, Some(parent));
        true
    }

    pub fn set_folders(&mut self, folders: &[FolderSeed]) {
        self.doc.commit();
        self.clear_list(&ROOT, "folders");
        for folder in folders {
            self.insert_folder(&folder.id, &folder.name);
        }
        for folder in folders {
            let _ = self.set_parent(&folder.id, folder.parent.as_deref());
        }
    }

    /// Same document: merge history, and surface same-line conflicts.
    /// A different document: the same page id stays one page.
    /// Two pages that only share a title stay two pages, because their ids differ.
    pub fn union(mut self, mut other: Self) -> Self {
        self.doc.commit();
        other.doc.commit();
        if self.doc_id() == other.doc_id() {
            let _ = self.doc.merge(&mut other.doc);
            self.doc.commit();
            self.harvest_conflicts();
            self.ensure_root();
            self
        } else {
            self.absorb(&other);
            self
        }
    }

    /// A conflict for screenshots and tests. The page shows `line_text`.
    pub fn add_conflict_on(&mut self, page_id: &str, line_text: &str, theirs: &str) -> bool {
        self.doc.commit();
        let Some((_, page)) = self.find_page(page_id) else {
            return false;
        };
        let Some(lines) = self.child(&page, "lines") else {
            return false;
        };
        let n = self.doc.length(&lines);
        for i in 0..n {
            let Some((_, line)) = self.doc.get(&lines, i).ok().flatten() else {
                continue;
            };
            if self.str_at(&line, "text").as_deref() != Some(line_text) {
                continue;
            }
            let Some(id) = self.str_at(&line, "id") else {
                continue;
            };
            let mut pending = self.read_conflicts(&page);
            pending.push((id, line_text.to_string(), theirs.to_string()));
            self.write_conflicts(&page, &pending);
            self.doc.commit();
            return true;
        }
        false
    }

    fn ensure_root(&mut self) {
        if self.root_str("doc").is_none() {
            let actor = self.doc.get_actor().to_string();
            let _ = self.doc.put(ROOT, "doc", actor.as_str());
        }
        if self.root_str("vault").is_none() {
            let _ = self.doc.put(ROOT, "vault", VAULT_ID);
        }
        if self.child(&ROOT, "pages").is_none() {
            let _ = self.doc.put_object(ROOT, "pages", ObjType::List);
        }
        if self.child(&ROOT, "folders").is_none() {
            let _ = self.doc.put_object(ROOT, "folders", ObjType::List);
        }
        if self.child(&ROOT, "places").is_none() {
            let _ = self.doc.put_object(ROOT, "places", ObjType::Map);
        }
        self.doc.commit();
    }

    /// Which folder holds a page. Absent means the page stays at the root.
    /// The folder list itself is [`Library::folders`].
    pub fn set_place(&mut self, page_id: &str, folder: Option<&str>) {
        self.doc.commit();
        let Some(map) = self.child(&ROOT, "places") else {
            return;
        };
        if let Some(folder) = folder {
            let _ = self.doc.put(&map, page_id, folder);
        } else {
            let _ = self.doc.delete(&map, page_id);
        }
        self.doc.commit();
    }

    pub fn place_of(&self, page_id: &str) -> Option<String> {
        let map = self.child(&ROOT, "places")?;
        self.str_at(&map, page_id)
    }

    pub fn places(&self) -> Vec<(String, String)> {
        let Some(map) = self.child(&ROOT, "places") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for key in self.doc.keys(&map) {
            if let Some(folder) = self.str_at(&map, &key) {
                out.push((key, folder));
            }
        }
        out
    }

    fn reconcile_sealed(
        &mut self,
        page_id: &str,
        local: &str,
        disk: Option<&str>,
    ) -> Vec<LineConflict> {
        let base = self.snapshot(page_id).unwrap_or_default();
        let Some(disk) = disk else {
            self.write_sealed(page_id, local, &[]);
            return Vec::new();
        };
        if disk == local || disk == base {
            self.write_sealed(page_id, local, &[]);
            return Vec::new();
        }
        if local == base {
            self.write_sealed(page_id, disk, &[]);
            return Vec::new();
        }
        let conflict = LineConflict {
            page_id: page_id.to_string(),
            line_id: "body".into(),
            ours: local.to_string(),
            theirs: disk.to_string(),
        };
        self.write_sealed(
            page_id,
            local,
            &[(
                conflict.line_id.clone(),
                conflict.ours.clone(),
                conflict.theirs.clone(),
            )],
        );
        vec![conflict]
    }

    fn write_sealed(&mut self, page_id: &str, body: &str, conflicts: &[(String, String, String)]) {
        let page = self.ensure_page(page_id);
        let _ = self.doc.put(&page, "sealed", true);
        let _ = self.doc.put(&page, "body", body);
        if let Some(lines) = self.child(&page, "lines") {
            self.clear_obj_list(&lines);
        } else {
            let _ = self.doc.put_object(&page, "lines", ObjType::List);
        }
        self.write_conflicts(&page, conflicts);
        self.doc.commit();
    }

    fn base_lines(&self, page_id: &str) -> Vec<SourceLine> {
        let Some((_, page)) = self.find_page(page_id) else {
            return Vec::new();
        };
        if self.bool_at(&page, "sealed") {
            return Vec::new();
        }
        let Some(lines) = self.child(&page, "lines") else {
            return Vec::new();
        };
        self.line_refs(&lines)
    }

    fn line_refs(&self, list: &automerge::ObjId) -> Vec<SourceLine> {
        let n = self.doc.length(list);
        #[cfg(test)]
        LINE_REFS_READ.set(LINE_REFS_READ.get() + n);
        let mut out = Vec::with_capacity(n);
        for item in self.doc.list_range(list, ..) {
            let exid = item.id();
            let Some(id) = self.str_at(&exid, "id") else {
                continue;
            };
            out.push(SourceLine {
                index: item.index,
                text: self.str_at(&exid, "text").unwrap_or_default(),
                exid,
                id,
            });
        }
        out
    }

    fn install(&mut self, page_id: &str, pieces: &[Piece<'_>]) -> Vec<LineConflict> {
        let page = self.ensure_page(page_id);
        let _ = self.doc.put(&page, "sealed", false);
        let _ = self.doc.delete(&page, "body");
        let list = if let Some(lines) = self.child(&page, "lines") {
            lines
        } else {
            self.doc
                .put_object(&page, "lines", ObjType::List)
                .unwrap_or_else(|_| self.child(&page, "lines").unwrap_or(ROOT))
        };
        self.doc.commit();
        let mut retained = pieces
            .iter()
            .rev()
            .filter_map(|piece| match piece {
                Piece::Keep { line, .. } | Piece::Conflict { line, .. } => line.map(|l| l.index),
            })
            .peekable();
        for index in (0..self.doc.length(&list)).rev() {
            if retained.next_if_eq(&index).is_none() {
                let _ = self.doc.delete(&list, index);
            }
        }
        debug_assert!(retained.next().is_none());
        self.doc.commit();

        let mut conflicts = Vec::new();
        for (at, piece) in pieces.iter().enumerate() {
            let (line, text, theirs) = match piece {
                Piece::Keep { line, text } => (line, text, None),
                Piece::Conflict { line, ours, theirs } => (line, ours, Some(theirs)),
            };
            let (object, id) = if let Some(line) = line {
                if line.text != *text {
                    let _ = self.doc.put(&line.exid, "text", text.as_str());
                    self.doc.commit();
                }
                if theirs.is_none() {
                    continue;
                }
                (line.exid.clone(), line.id.clone())
            } else {
                let id = self.mint();
                let Ok(ex) = self.doc.insert_object(&list, at, ObjType::Map) else {
                    continue;
                };
                let _ = self.doc.put(&ex, "id", id.as_str());
                let _ = self.doc.put(&ex, "text", text.as_str());
                self.doc.commit();
                (ex, id)
            };
            if let Some(theirs) = theirs {
                conflicts.push((object, id, text.clone(), theirs.clone()));
            }
        }
        let added = self.bind_line_conflicts(&list, conflicts, Vec::new());
        let mut pending = Vec::new();
        if let Some(choices) = self.conflict_list(&page) {
            pending = self.retain_line_conflicts(&choices, pieces);
            self.append_conflicts(&choices, &added);
        }
        self.doc.commit();
        pending
            .into_iter()
            .chain(added)
            .map(|(line_id, ours, theirs)| LineConflict {
                page_id: page_id.to_string(),
                line_id,
                ours,
                theirs,
            })
            .collect()
    }

    fn retain_line_conflicts(
        &mut self,
        list: &automerge::ObjId,
        pieces: &[Piece<'_>],
    ) -> Vec<(String, String, String)> {
        let n = self.doc.length(list);
        if n == 0 {
            return Vec::new();
        }
        let mut kept: HashMap<_, Vec<_>> = HashMap::new();
        let mut entries = Vec::with_capacity(n);
        for index in 0..n {
            if let Some(row) = self.read_conflict_at(list, index) {
                kept.entry(row.0.clone()).or_default();
                entries.push((index, row));
            }
        }
        for piece in pieces {
            if let Piece::Keep {
                line: Some(line),
                text,
            } = piece
                && line.text == *text
                && let Some(values) = kept.get_mut(&line.id)
            {
                values.extend(self.all_str(&line.exid, "text"));
            }
        }
        let mut pending = Vec::with_capacity(entries.len());
        for (index, (id, ours, theirs)) in entries.into_iter().rev() {
            if kept[&id].contains(&ours) {
                pending.push((id, ours, theirs));
            } else {
                let _ = self.doc.delete(list, index);
            }
        }
        pending.reverse();
        pending
    }

    fn bind_line_conflicts(
        &mut self,
        list: &automerge::ObjId,
        found: Vec<(automerge::ObjId, String, String, String)>,
        mut pending: Vec<(String, String, String)>,
    ) -> Vec<(String, String, String)> {
        if found.is_empty() {
            return pending;
        }
        let mut used = HashSet::new();
        let mut repeated = HashSet::new();
        for item in self.doc.list_range(list, ..) {
            if let Some(id) = self.str_at(&item.id(), "id")
                && !used.insert(id.clone())
            {
                repeated.insert(id);
            }
        }
        used.extend(pending.iter().map(|(id, _, _)| id.clone()));
        let known = pending.len();
        for (line, mut id, ours, theirs) in found {
            if repeated.contains(&id)
                && let Some(fresh) = (0..=used.len())
                    .map(|_| self.mint())
                    .find(|key| used.insert(key.clone()))
                && self.doc.put(&line, "id", fresh.as_str()).is_ok()
            {
                if let Some(old) = pending[..known]
                    .iter_mut()
                    .find(|(key, a, b)| key == &id && a == &ours && b == &theirs)
                {
                    old.0 = fresh;
                    continue;
                }
                id = fresh;
            }
            if !pending[..known].iter().any(|(key, _, _)| key == &id) {
                pending.push((id, ours, theirs));
            }
        }
        pending
    }

    fn conflict_pages(&self) -> Vec<(String, automerge::ObjId)> {
        let Some(pages) = self.child(&ROOT, "pages") else {
            return Vec::new();
        };
        let n = self.doc.length(&pages);
        let mut first_by_id = HashMap::with_capacity(n);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let Some((_, page)) = self.doc.get(&pages, i).ok().flatten() else {
                break;
            };
            if let Some(id) = self.str_at(&page, "id") {
                let first = first_by_id.entry(id.clone()).or_insert(page);
                out.push((id, first.clone()));
            }
        }
        out
    }

    fn harvest_conflicts(&mut self) {
        for (_, page) in self.conflict_pages() {
            if self.bool_at(&page, "sealed") {
                let all = self.all_str(&page, "body");
                if all.len() > 1 {
                    self.write_conflicts(&page, &[("body".into(), all[0].clone(), all[1].clone())]);
                }
                continue;
            }
            let Some(lines) = self.child(&page, "lines") else {
                continue;
            };
            let n = self.doc.length(&lines);
            let mut found = Vec::new();
            for i in 0..n {
                let Some((_, line)) = self.doc.get(&lines, i).ok().flatten() else {
                    continue;
                };
                let all = self.all_str(&line, "text");
                if all.len() > 1 {
                    let lid = self.str_at(&line, "id").unwrap_or_else(|| format!("c{i}"));
                    found.push((line, lid, all[0].clone(), all[1].clone()));
                }
            }
            if !found.is_empty() {
                let pending = self.bind_line_conflicts(&lines, found, self.read_conflicts(&page));
                self.write_conflicts(&page, &pending);
            }
        }
        self.doc.commit();
    }

    fn absorb(&mut self, other: &Library) {
        for id in other.page_ids() {
            let Some(text) = other.snapshot(&id) else {
                continue;
            };
            if let Some(mine) = self.snapshot(&id) {
                if mine == text {
                    continue;
                }
                let combined = union_lines(&mine, &text);
                self.reconcile(&id, &combined, None);
            } else {
                self.reconcile(&id, &text, None);
            }
        }
        for folder in other.folders() {
            if self.find_folder(&folder.id).is_none() {
                self.insert_folder(&folder.id, &folder.name);
                let _ = self.set_parent(&folder.id, folder.parent.as_deref());
            }
        }
        self.keep_shared_state(other);
    }

    fn ensure_page(&mut self, page_id: &str) -> automerge::ObjId {
        self.doc.commit();
        if let Some((_, page)) = self.find_page(page_id) {
            return page;
        }
        let pages = if let Some(pages) = self.child(&ROOT, "pages") {
            pages
        } else {
            self.doc
                .put_object(ROOT, "pages", ObjType::List)
                .unwrap_or(ROOT)
        };
        let at = self.doc.length(&pages);
        let page = self
            .doc
            .insert_object(&pages, at, ObjType::Map)
            .unwrap_or(ROOT);
        let _ = self.doc.put(&page, "id", page_id);
        let _ = self.doc.put(&page, "sealed", false);
        let _ = self.doc.put_object(&page, "lines", ObjType::List);
        let _ = self.doc.put_object(&page, "conflicts", ObjType::List);
        self.doc.commit();
        page
    }

    fn find_page(&self, page_id: &str) -> Option<(usize, automerge::ObjId)> {
        let pages = self.child(&ROOT, "pages")?;
        let n = self.doc.length(&pages);
        for i in 0..n {
            let (_, page) = self.doc.get(&pages, i).ok().flatten()?;
            if self.str_at(&page, "id").as_deref() == Some(page_id) {
                return Some((i, page));
            }
        }
        None
    }

    fn find_folder(&self, id: &str) -> Option<automerge::ObjId> {
        let list = self.child(&ROOT, "folders")?;
        let n = self.doc.length(&list);
        for i in 0..n {
            let (_, folder) = self.doc.get(&list, i).ok().flatten()?;
            if self.str_at(&folder, "id").as_deref() == Some(id) {
                return Some(folder);
            }
        }
        None
    }

    fn insert_folder(&mut self, id: &str, name: &str) {
        if self.find_folder(id).is_some() {
            if let Some(folder) = self.find_folder(id) {
                let _ = self.doc.put(&folder, "name", name);
                self.doc.commit();
            }
            return;
        }
        let list = if let Some(list) = self.child(&ROOT, "folders") {
            list
        } else {
            self.doc
                .put_object(ROOT, "folders", ObjType::List)
                .unwrap_or(ROOT)
        };
        let at = self.doc.length(&list);
        let folder = self
            .doc
            .insert_object(&list, at, ObjType::Map)
            .unwrap_or(ROOT);
        let _ = self.doc.put(&folder, "id", id);
        let _ = self.doc.put(&folder, "name", name);
        self.doc.commit();
    }

    fn write_parent(&mut self, id: &str, parent: Option<&str>) {
        let Some(folder) = self.find_folder(id) else {
            return;
        };
        if let Some(parent) = parent {
            let _ = self.doc.put(&folder, "parent", parent);
        } else {
            let _ = self.doc.delete(&folder, "parent");
        }
        self.doc.commit();
    }

    fn chain_contains(&self, start: &str, target: &str) -> bool {
        let mut cur = Some(start.to_string());
        let mut guard = 0;
        while let Some(id) = cur {
            if id == target {
                return true;
            }
            cur = self.parent_of(&id);
            guard += 1;
            if guard > 16 {
                return true;
            }
        }
        false
    }

    fn depth_of(&self, id: &str) -> usize {
        let mut depth = 1usize;
        let mut cur = self.parent_of(id);
        let mut guard = 0;
        while let Some(parent) = cur {
            depth += 1;
            cur = self.parent_of(&parent);
            guard += 1;
            if guard > 16 {
                break;
            }
        }
        depth
    }

    fn break_folder_problems(&mut self) {
        let folders = self.folders();
        for folder in &folders {
            if let Some(parent) = &folder.parent
                && (parent == &folder.id || self.chain_contains(parent, &folder.id))
            {
                self.write_parent(&folder.id, None);
            }
        }
        let folders = self.folders();
        for folder in folders {
            if let Some(parent) = &folder.parent
                && self.depth_of(parent) + 1 > MAX_FOLDER_DEPTH
            {
                self.write_parent(&folder.id, None);
            }
        }
    }

    fn clear_list(&mut self, parent: &automerge::ObjId, key: &str) {
        let Some(list) = self.child(parent, key) else {
            return;
        };
        self.clear_obj_list(&list);
    }

    fn clear_obj_list(&mut self, list: &automerge::ObjId) {
        let mut guard = self.doc.length(list);
        while self.doc.length(list) > 0 && guard > 0 {
            guard -= 1;
            let last = self.doc.length(list) - 1;
            if self.doc.delete(list, last).is_err() {
                break;
            }
        }
        self.doc.commit();
    }

    fn read_conflict_at(
        &self,
        list: &automerge::ObjId,
        index: usize,
    ) -> Option<(String, String, String)> {
        let (_, item) = self.doc.get(list, index).ok().flatten()?;
        Some((
            self.str_at(&item, "line")?,
            self.str_at(&item, "ours").unwrap_or_default(),
            self.str_at(&item, "theirs").unwrap_or_default(),
        ))
    }

    fn read_conflicts(&self, page: &automerge::ObjId) -> Vec<(String, String, String)> {
        let Some(list) = self.child(page, "conflicts") else {
            return Vec::new();
        };
        (0..self.doc.length(&list))
            .filter_map(|i| self.read_conflict_at(&list, i))
            .collect()
    }

    fn conflict_list(&mut self, page: &automerge::ObjId) -> Option<automerge::ObjId> {
        self.child(page, "conflicts")
            .or_else(|| self.doc.put_object(page, "conflicts", ObjType::List).ok())
    }

    fn write_conflicts(&mut self, page: &automerge::ObjId, conflicts: &[(String, String, String)]) {
        if let Some(list) = self.conflict_list(page) {
            self.clear_obj_list(&list);
            self.append_conflicts(&list, conflicts);
        }
    }

    fn append_conflicts(
        &mut self,
        list: &automerge::ObjId,
        conflicts: &[(String, String, String)],
    ) {
        for (line, ours, theirs) in conflicts {
            let at = self.doc.length(list);
            let Ok(item) = self.doc.insert_object(list, at, ObjType::Map) else {
                continue;
            };
            let _ = self.doc.put(&item, "line", line.as_str());
            let _ = self.doc.put(&item, "ours", ours.as_str());
            let _ = self.doc.put(&item, "theirs", theirs.as_str());
        }
        self.doc.commit();
    }

    fn mint(&mut self) -> String {
        let n = match self.doc.get(ROOT, "next").ok().flatten().map(|(v, _)| v) {
            Some(Value::Scalar(v)) => match v.as_ref() {
                ScalarValue::Int(i) => *i,
                ScalarValue::Uint(u) => *u as i64,
                _ => 1,
            },
            _ => 1,
        };
        let _ = self.doc.put(ROOT, "next", n.saturating_add(1));
        format!("l{n:x}")
    }

    fn child(&self, parent: &automerge::ObjId, key: &str) -> Option<automerge::ObjId> {
        let (value, id) = self.doc.get(parent, key).ok().flatten()?;
        match value {
            Value::Object(_) => Some(id),
            _ => None,
        }
    }

    fn root_str(&self, key: &str) -> Option<String> {
        self.str_at(&ROOT, key)
    }

    fn str_at(&self, obj: &automerge::ObjId, key: &str) -> Option<String> {
        #[cfg(test)]
        if key == "id" {
            ID_READS.set(ID_READS.get() + 1);
        }
        let (value, _) = self.doc.get(obj, key).ok().flatten()?;
        match value {
            Value::Scalar(v) => match v.as_ref() {
                ScalarValue::Str(s) => Some(s.to_string()),
                _ => None,
            },
            _ => None,
        }
    }

    fn written_at(&self, page_id: &str, heads: &[ChangeHash]) -> Option<String> {
        let pages = self.child(&ROOT, "pages")?;
        let n = self.doc.length_at(&pages, heads);
        for i in 0..n {
            let (_, page) = self.doc.get_at(&pages, i, heads).ok().flatten()?;
            if self.str_at_heads(&page, "id", heads).as_deref() != Some(page_id) {
                continue;
            }
            return self.str_at_heads(&page, "written", heads);
        }
        None
    }

    /// Bring another device's pages into this one.
    ///
    /// The same page id stays one page. A deletion on one side and a new line
    /// on the other both remain when the two copies share a start. A locked
    /// page stays on that same id. Two pages that only share a title stay two
    /// pages, because their ids differ.
    fn fold_other(&mut self, mut other: Library) {
        let mut ids = self.page_ids();
        for id in other.page_ids() {
            if !ids.iter().any(|have| have == &id) {
                ids.push(id);
            }
        }
        for id in ids {
            let ours = self.snapshot(&id);
            let theirs = other.snapshot(&id);
            match (ours, theirs) {
                (None, Some(text)) => {
                    self.reconcile(&id, &text, None);
                    self.note_written(&id, &text);
                }
                (Some(_), None) | (None, None) => {}
                (Some(ours), Some(theirs)) if ours == theirs => {}
                (Some(ours), Some(theirs)) if is_sealed(&ours) || is_sealed(&theirs) => {
                    self.reconcile(&id, &ours, Some(&theirs));
                }
                (Some(ours), Some(theirs)) => {
                    let origin_ours = self.page_origin(&id);
                    let origin_theirs = other.page_origin(&id);
                    if let (Some(start_ours), Some(start_theirs)) = (origin_ours, origin_theirs)
                        && start_ours == start_theirs
                    {
                        if self.snapshot(&id).as_deref() != Some(start_ours.as_str()) {
                            self.reconcile(&id, &start_ours, None);
                        }
                        self.reconcile(&id, &ours, Some(&theirs));
                    } else {
                        let combined = union_lines(&ours, &theirs);
                        self.reconcile(&id, &combined, None);
                    }
                }
            }
        }
        self.keep_shared_state(&other);
    }

    fn str_at_heads(
        &self,
        obj: &automerge::ObjId,
        key: &str,
        heads: &[ChangeHash],
    ) -> Option<String> {
        let (value, _) = self.doc.get_at(obj, key, heads).ok().flatten()?;
        match value {
            Value::Scalar(v) => match v.as_ref() {
                ScalarValue::Str(s) => Some(s.to_string()),
                _ => None,
            },
            _ => None,
        }
    }

    fn bool_at(&self, obj: &automerge::ObjId, key: &str) -> bool {
        match self.doc.get(obj, key).ok().flatten().map(|(v, _)| v) {
            Some(Value::Scalar(v)) => matches!(v.as_ref(), ScalarValue::Boolean(true)),
            _ => false,
        }
    }

    fn all_str(&self, obj: &automerge::ObjId, key: &str) -> Vec<String> {
        let Ok(all) = self.doc.get_all(obj, key) else {
            return Vec::new();
        };
        all.into_iter()
            .filter_map(|(value, _)| match value {
                Value::Scalar(v) => match v.as_ref() {
                    ScalarValue::Str(s) => Some(s.to_string()),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }
}

impl Default for Library {
    fn default() -> Self {
        Self::new()
    }
}

/// Merge two devices' page sets.
///
/// `pages` are the copies each device is showing. They are folded into that
/// device's document first. The result is one document and the text it shows.
/// A page that only one device has is kept. A deleted line is not put back.
pub fn merge_libraries(
    local_doc: &[u8],
    local_pages: &[(String, String)],
    remote_doc: &[u8],
    remote_pages: &[(String, String)],
) -> (Vec<u8>, Vec<(String, String)>) {
    let mut local = prepare_library(local_doc, local_pages);
    let mut remote = prepare_library(remote_doc, remote_pages);
    if remote.doc_id() < local.doc_id() {
        std::mem::swap(&mut local, &mut remote);
    }
    let merged = if local.doc_id() == remote.doc_id() {
        local.union(remote)
    } else {
        local.fold_other(remote);
        local
    };
    finish_library(merged, local_pages, remote_pages)
}

/// Merge this device's pages into a set that already syncs, the first time.
///
/// Two libraries that started apart count their own revisions, so "later"
/// means nothing between them. Where both have the same setting, handle, or
/// folder, the set's copy is kept. Once this device holds the set's document
/// the two are one library, and this is the same as [`merge_libraries`].
pub fn join_libraries(
    local_doc: &[u8],
    local_pages: &[(String, String)],
    set_doc: &[u8],
    set_pages: &[(String, String)],
) -> (Vec<u8>, Vec<(String, String)>) {
    let yielded = match (Library::load(local_doc), Library::load(set_doc)) {
        (Ok(mut local), Ok(set)) if local.doc_id() != set.doc_id() => {
            local.yield_shared();
            Some(local.save())
        }
        _ => None,
    };
    merge_libraries(
        yielded.as_deref().unwrap_or(local_doc),
        local_pages,
        set_doc,
        set_pages,
    )
}

fn prepare_library(doc: &[u8], pages: &[(String, String)]) -> Library {
    let mut lib = Library::load(doc).unwrap_or_else(|_| Library::new());
    for (id, text) in pages {
        if id.is_empty() {
            continue;
        }
        // A page the document no longer carries is added once after the merge.
        // Putting it back on each side first makes two copies, and the new
        // lines disappear.
        let shown = lib.snapshot(id);
        if shown.is_none() {
            continue;
        }
        if shown.as_deref() != Some(text.as_str()) {
            lib.reconcile(id, text, None);
            lib.note_written(id, text);
        }
    }
    lib
}

fn finish_library(
    mut lib: Library,
    local_pages: &[(String, String)],
    remote_pages: &[(String, String)],
) -> (Vec<u8>, Vec<(String, String)>) {
    let mut pending: Vec<(String, Vec<&str>)> = Vec::new();
    for (id, text) in local_pages.iter().chain(remote_pages.iter()) {
        if id.is_empty() {
            continue;
        }
        if let Some((_, texts)) = pending.iter_mut().find(|(have, _)| have == id) {
            if !texts.contains(&text.as_str()) {
                texts.push(text.as_str());
            }
        } else {
            pending.push((id.clone(), vec![text.as_str()]));
        }
    }
    for (id, texts) in pending {
        if lib.snapshot(&id).is_some() {
            continue;
        }
        let combined = union_many(&texts);
        lib.reconcile(&id, &combined, None);
        lib.note_written(&id, &combined);
    }
    let mut seen = HashSet::new();
    let pages = lib
        .page_ids()
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .filter_map(|id| lib.snapshot(&id).map(|text| (id, text)))
        .collect();
    (lib.save(), pages)
}

fn union_many(texts: &[&str]) -> String {
    let mut combined = String::new();
    for text in texts {
        combined = if combined.is_empty() {
            (*text).to_string()
        } else {
            union_lines(&combined, text)
        };
    }
    combined
}

pub fn is_sealed(text: &str) -> bool {
    text.starts_with(LOCK_PREFIX)
}

pub fn content_hash(text: &str) -> String {
    let dig = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(dig.len() * 2);
    for byte in dig {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').map(str::to_string).collect()
    }
}

/// Lines from either copy, in order, without a second page.
fn union_lines(ours: &str, theirs: &str) -> String {
    let mut lines = Vec::new();
    for line in ours.lines().chain(theirs.lines()) {
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    let mut text = lines.join("\n");
    if ours.ends_with('\n') || theirs.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn merge_pieces<'a>(base: &'a [SourceLine], ours: &[String], theirs: &[String]) -> Vec<Piece<'a>> {
    let base_text: Vec<String> = base.iter().map(|l| l.text.clone()).collect();
    let ma = lcs(&base_text, ours);
    let mb = lcs(&base_text, theirs);
    let mut ia = 0;
    let mut ib = 0;
    let mut bp = 0;
    let mut op = 0;
    let mut tp = 0;
    let mut out = Vec::new();
    let mut guard = base.len() + ours.len() + theirs.len() + 2;
    while bp < base.len() || op < ours.len() || tp < theirs.len() {
        if guard == 0 {
            break;
        }
        guard -= 1;
        let a_here = ma.get(ia).copied().filter(|&(b, o)| b == bp && o == op);
        let t_here = mb.get(ib).copied().filter(|&(b, t)| b == bp && t == tp);
        if a_here.is_some() && t_here.is_some() && bp < base.len() {
            out.push(Piece::Keep {
                line: Some(&base[bp]),
                text: base[bp].text.clone(),
            });
            bp += 1;
            op += 1;
            tp += 1;
            ia += 1;
            ib += 1;
            continue;
        }
        let mut look_a = ia;
        let mut look_b = ib;
        let mut anchor = None;
        while look_a < ma.len() && look_b < mb.len() {
            let (ba, oa) = ma[look_a];
            let (bb, tb) = mb[look_b];
            if ba < bp || oa < op {
                look_a += 1;
                continue;
            }
            if bb < bp || tb < tp {
                look_b += 1;
                continue;
            }
            if ba == bb {
                anchor = Some((ba, oa, tb, look_a, look_b));
                break;
            } else if ba < bb {
                look_a += 1;
            } else {
                look_b += 1;
            }
        }
        let (b_end, o_end, t_end, next_ia, next_ib) = match anchor {
            Some(found) => found,
            None => (base.len(), ours.len(), theirs.len(), ma.len(), mb.len()),
        };
        if b_end == bp && o_end == op && t_end == tp {
            let o = ours.get(op).cloned().unwrap_or_default();
            let t = theirs.get(tp).cloned().unwrap_or_default();
            let line = base.get(bp);
            if bp < base.len() && o == base[bp].text {
                if tp < theirs.len() {
                    out.push(Piece::Keep { line, text: t });
                }
            } else if bp < base.len() && t == base[bp].text {
                if op < ours.len() {
                    out.push(Piece::Keep { line, text: o });
                }
            } else if bp >= base.len() {
                if op < ours.len() {
                    out.push(Piece::Keep {
                        line: None,
                        text: o.clone(),
                    });
                }
                if tp < theirs.len() && t != o {
                    out.push(Piece::Keep {
                        line: None,
                        text: theirs[tp].clone(),
                    });
                }
            } else if op < ours.len() || tp < theirs.len() {
                out.push(Piece::Conflict {
                    line,
                    ours: o,
                    theirs: t,
                });
            }
            if bp < base.len() {
                bp += 1;
            }
            if op < ours.len() {
                op += 1;
            }
            if tp < theirs.len() {
                tp += 1;
            }
            continue;
        }
        out.extend(merge_hunk(
            &base[bp..b_end],
            &ours[op..o_end],
            &theirs[tp..t_end],
        ));
        bp = b_end;
        op = o_end;
        tp = t_end;
        ia = next_ia;
        ib = next_ib;
    }
    out
}

fn merge_hunk<'a>(base: &'a [SourceLine], ours: &[String], theirs: &[String]) -> Vec<Piece<'a>> {
    if ours == theirs {
        return adopt(base, ours);
    }
    if chunk_eq(base, ours) {
        return adopt(base, theirs);
    }
    if chunk_eq(base, theirs) {
        return adopt(base, ours);
    }
    if base.is_empty() {
        // Both sides added these lines. The same line on both sides is one
        // line: a copy that already arrived must not be inserted again.
        return merge_inserts(ours, theirs);
    }
    if base.len() == 1 && ours.len() == 1 && theirs.len() == 1 {
        return vec![Piece::Conflict {
            line: Some(&base[0]),
            ours: ours[0].clone(),
            theirs: theirs[0].clone(),
        }];
    }
    let n = ours.len().max(theirs.len()).max(base.len());
    let mut out = Vec::new();
    for i in 0..n {
        let o = ours.get(i).cloned();
        let t = theirs.get(i).cloned();
        let line = base.get(i);
        match (o, t) {
            (Some(o), Some(t)) if o == t => out.push(Piece::Keep { line, text: o }),
            (Some(o), Some(t)) => {
                let base_text = line.map(|l| l.text.as_str());
                if base_text == Some(o.as_str()) {
                    out.push(Piece::Keep { line, text: t });
                } else if base_text == Some(t.as_str()) {
                    out.push(Piece::Keep { line, text: o });
                } else {
                    out.push(Piece::Conflict {
                        line,
                        ours: o,
                        theirs: t,
                    });
                }
            }
            (Some(o), None) => out.push(Piece::Keep {
                line: None,
                text: o,
            }),
            (None, Some(t)) => out.push(Piece::Keep {
                line: None,
                text: t,
            }),
            (None, None) => {}
        }
    }
    out
}

/// Lines both sides added, in order. A line that shows up on each side once
/// stays once. A line only one side added stays too.
fn merge_inserts(ours: &[String], theirs: &[String]) -> Vec<Piece<'static>> {
    let keep = |text: &String| Piece::Keep {
        line: None,
        text: text.clone(),
    };
    if ours.is_empty() {
        return theirs.iter().map(keep).collect();
    }
    if theirs.is_empty() {
        return ours.iter().map(keep).collect();
    }
    let matches = lcs(ours, theirs);
    let mut out = Vec::new();
    let mut oi = 0;
    let mut ti = 0;
    for (om, tm) in matches {
        while oi < om {
            out.push(keep(&ours[oi]));
            oi += 1;
        }
        while ti < tm {
            out.push(keep(&theirs[ti]));
            ti += 1;
        }
        out.push(keep(&ours[om]));
        oi = om + 1;
        ti = tm + 1;
    }
    while oi < ours.len() {
        out.push(keep(&ours[oi]));
        oi += 1;
    }
    while ti < theirs.len() {
        out.push(keep(&theirs[ti]));
        ti += 1;
    }
    out
}

fn chunk_eq(base: &[SourceLine], side: &[String]) -> bool {
    base.len() == side.len() && base.iter().zip(side).all(|(line, text)| line.text == *text)
}

fn adopt<'a>(base: &'a [SourceLine], side: &[String]) -> Vec<Piece<'a>> {
    if side.is_empty() {
        return Vec::new();
    }
    let base_text: Vec<String> = base.iter().map(|l| l.text.clone()).collect();
    let matches = lcs(&base_text, side);
    let mut out = Vec::new();
    let mut bi = 0;
    let mut si = 0;
    let mut anchors = matches;
    anchors.push((base.len(), side.len()));
    for (bm, sm) in anchors {
        let base_gap = bm.saturating_sub(bi);
        let side_gap = sm.saturating_sub(si);
        if base_gap == side_gap {
            for k in 0..side_gap {
                out.push(Piece::Keep {
                    line: base.get(bi + k),
                    text: side[si + k].clone(),
                });
            }
        } else if base_gap == 0 {
            for k in 0..side_gap {
                out.push(Piece::Keep {
                    line: None,
                    text: side[si + k].clone(),
                });
            }
        } else if side_gap != 0 {
            let n = base_gap.min(side_gap);
            for k in 0..n {
                out.push(Piece::Keep {
                    line: base.get(bi + k),
                    text: side[si + k].clone(),
                });
            }
            for k in n..side_gap {
                out.push(Piece::Keep {
                    line: None,
                    text: side[si + k].clone(),
                });
            }
        }
        if bm < base.len() && sm < side.len() {
            out.push(Piece::Keep {
                line: Some(&base[bm]),
                text: side[sm].clone(),
            });
            bi = bm + 1;
            si = sm + 1;
        } else {
            bi = bm;
            si = sm;
        }
    }
    out
}

fn lcs(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let n = a.len();
    let m = b.len();
    if n == 0 || m == 0 {
        return Vec::new();
    }
    if n.saturating_mul(m) > 250_000 {
        return sparse_matches(a, b).unwrap_or_else(|| indexed_matches(a, b));
    }
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if a[i] == b[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    trace_matches(a, b, dp[0][0] as usize, |i, j, _| {
        dp[i + 1][j] >= dp[i][j + 1]
    })
}

fn trace_matches(
    a: &[String],
    b: &[String],
    count: usize,
    can_delete: impl Fn(usize, usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let mut out = Vec::with_capacity(count);
    let (mut i, mut j) = (0, 0);
    while out.len() < count {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if can_delete(i, j, count - out.len()) {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

fn sparse_matches(a: &[String], b: &[String]) -> Option<Vec<(usize, usize)>> {
    const MAX_EDITS: usize = 64;
    let (n, m) = (a.len(), b.len());
    if n.abs_diff(m) > MAX_EDITS {
        return None;
    }
    let mut suffixes: Vec<Vec<usize>> = Vec::new();
    for edits in 0..=MAX_EDITS {
        let mut layer = Vec::with_capacity(edits + 1);
        for deleted in 0..=edits {
            let inserted = edits - deleted;
            let mut matched = 0;
            if deleted > 0 {
                matched = suffixes[edits - 1][deleted - 1];
            }
            if inserted > 0 {
                matched = matched.max(suffixes[edits - 1][deleted]);
            }
            while deleted + matched < n
                && inserted + matched < m
                && a[n - deleted - matched - 1] == b[m - inserted - matched - 1]
            {
                matched += 1;
            }
            if deleted + matched == n && inserted + matched == m {
                return Some(trace_matches(a, b, matched, |i, j, remaining| {
                    let deletes = n - i - remaining;
                    let inserts = m - j - remaining;
                    deletes > 0 && suffixes[deletes + inserts - 1][deletes - 1] >= remaining
                }));
            }
            layer.push(matched);
        }
        suffixes.push(layer);
    }
    None
}

fn indexed_matches(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    fn index(lines: &[String]) -> HashMap<&str, Vec<usize>> {
        let mut positions = HashMap::<_, Vec<usize>>::new();
        for (i, line) in lines.iter().enumerate() {
            positions.entry(line.as_str()).or_default().push(i);
        }
        positions
    }

    fn rank(rows: &[usize], start: usize) -> (usize, usize) {
        let remaining = &rows[rows.partition_point(|&p| p < start)..];
        match remaining.first() {
            Some(&row) => (remaining.len(), row - start),
            None => (usize::MAX, usize::MAX),
        }
    }

    let left = index(a);
    let right = index(b);
    let mut from_a = a
        .iter()
        .enumerate()
        .map(|(i, line)| (i, right.get(line.as_str()).map_or(&[][..], Vec::as_slice)))
        .peekable();
    let mut from_b = b
        .iter()
        .enumerate()
        .map(|(j, line)| (j, left.get(line.as_str()).map_or(&[][..], Vec::as_slice)))
        .peekable();
    let mut out = Vec::new();
    while let (Some(&(i, in_b)), Some(&(j, in_a))) = (from_a.peek(), from_b.peek()) {
        if a[i] == b[j] {
            out.push((i, j));
            from_a.next();
            from_b.next();
        } else if rank(in_a, i) <= rank(in_b, j) {
            from_a.next();
        } else {
            from_b.next();
        }
    }
    align_repeated_lines(a, b, &mut out);
    out
}

fn align_repeated_lines(a: &[String], b: &[String], matches: &mut [(usize, usize)]) {
    let mut end = a.len();
    for (i, j) in matches.iter_mut().rev() {
        end -= 1;
        while a[end] != b[*j] {
            end -= 1;
        }
        *i = end;
    }
    let (mut start, mut next) = (0, 0);
    for (i, j) in matches {
        if *j == next {
            while a[start] != b[*j] {
                start += 1;
            }
            *i = start;
        }
        start = *i + 1;
        next = *j + 1;
    }
}

fn bool_at_heads(
    doc: &AutoCommit,
    obj: &automerge::ObjId,
    key: &str,
    heads: &[ChangeHash],
) -> bool {
    match doc.get_at(obj, key, heads).ok().flatten().map(|(v, _)| v) {
        Some(Value::Scalar(v)) => matches!(v.as_ref(), ScalarValue::Boolean(true)),
        _ => false,
    }
}

fn object_at(
    doc: &AutoCommit,
    obj: &automerge::ObjId,
    key: &str,
    heads: &[ChangeHash],
) -> Option<automerge::ObjId> {
    let (value, id) = doc.get_at(obj, key, heads).ok().flatten()?;
    match value {
        Value::Object(_) => Some(id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod line_alignment;

    #[test]
    fn opening_a_saved_library_does_not_initialize_unrelated_data() {
        assert!(Library::load_saved(&[]).is_err());
        let mut foreign = AutoCommit::new();
        foreign.put(ROOT, "other", "value").unwrap();
        assert!(Library::load_saved(&foreign.save()).is_err());
        let mut library = Library::new();
        let reopened = Library::load_saved(&library.save()).unwrap();
        assert_eq!(reopened.doc_id(), library.doc_id());
        assert!(reopened.page_ids().is_empty());
    }

    #[test]
    fn migrating_pages_round_trips_and_names_the_vault() {
        let mut lib = Library::new();
        lib.reconcile("trip", "# Trip Budget\nferry = 40\n", None);
        lib.note_written("trip", "# Trip Budget\nferry = 40\n");
        lib.reconcile("groceries", "milk $3\n", None);
        lib.set_folders(&[FolderSeed {
            id: "trips".into(),
            name: "Trips".into(),
            parent: None,
        }]);
        assert_eq!(lib.vault(), VAULT_ID);
        assert_eq!(
            lib.snapshot("trip").as_deref(),
            Some("# Trip Budget\nferry = 40\n")
        );
        assert_eq!(lib.snapshot("groceries").as_deref(), Some("milk $3\n"));
        assert_eq!(
            lib.written_hash("trip").as_deref(),
            Some(content_hash("# Trip Budget\nferry = 40\n").as_str())
        );
        let bytes = lib.save();
        let loaded = Library::load(&bytes).unwrap();
        assert_eq!(loaded.doc_id(), lib.doc_id());
        assert_eq!(loaded.vault(), "personal");
        assert_eq!(
            loaded.snapshot("trip").as_deref(),
            Some("# Trip Budget\nferry = 40\n")
        );
        assert_eq!(loaded.folders()[0].name, "Trips");
    }

    #[test]
    fn written_hashes_use_the_first_page_even_when_it_has_no_hash() {
        let mut lib = Library::new();
        lib.reconcile("fare", "40", None);
        lib.note_written("fare", "40");
        lib.reconcile("meal", "20", None);
        for id in ["fare", "meal"] {
            let duplicate = lib.ensure_page("another");
            lib.note_written("another", "60");
            lib.doc.put(&duplicate, "id", id).unwrap();
        }
        let lib = Library::load(&lib.save()).unwrap();
        let hashes = lib.written_hashes();
        assert_eq!(hashes.len(), 2);
        assert_eq!(hashes["fare"], lib.written_hash("fare"));
        assert_eq!(hashes["meal"], None);
    }

    #[test]
    fn written_hashes_ignore_a_map_in_place_of_the_page_list() {
        let mut lib = Library::new();
        let pages = lib.doc.put_object(ROOT, "pages", ObjType::Map).unwrap();
        let page = lib.doc.put_object(&pages, "first", ObjType::Map).unwrap();
        lib.doc.put(&page, "id", "fare").unwrap();
        lib.doc.put(&page, "written", content_hash("40")).unwrap();
        let lib = Library::load(&lib.save()).unwrap();
        assert_eq!(lib.written_hash("fare"), None);
        assert!(lib.written_hashes().is_empty());
    }

    #[test]
    fn importing_and_saving_read_the_source_lines_only_once() {
        let mut lib = Library::new();
        let original = (1..=32)
            .map(|i| format!("{i} + 2"))
            .collect::<Vec<_>>()
            .join("\n");
        let edited = original.replace("16 + 2", "16 + 3");
        let inserted = format!("fare = 40\n{edited}");
        let mut previous = 0;
        for text in [&original, &edited, &edited, &inserted, &original] {
            LINE_REFS_READ.set(0);
            assert!(lib.reconcile("trip", text, None).is_empty());
            assert_eq!(LINE_REFS_READ.get(), previous);
            assert_eq!(lib.snapshot("trip").as_ref(), Some(text));
            previous = text.lines().count();
        }
    }

    #[test]
    fn inserts_and_deletes_keep_repeated_lines_and_conflicts_in_place() {
        let mut lib = Library::new();
        let original = "# Trip\nmilk\nmilk\nold\n\nfare = 5\n";
        lib.reconcile("trip", original, None);
        lib.note_written("trip", original);
        let heads = lib.heads();
        let mut lib = Library::load(&lib.save()).unwrap();
        let ours = "dock\n# Trip\nmilk\nmilk\n\nfare = 6\n";
        let theirs = "# Trip\nmilk\nmilk\nold\n\nfare = 7\n";
        let conflicts = lib.reconcile("trip", ours, Some(theirs));
        assert_eq!(
            conflicts,
            [LineConflict {
                page_id: "trip".into(),
                line_id: "l6".into(),
                ours: "fare = 6".into(),
                theirs: "fare = 7".into(),
            }]
        );
        let mut lib = Library::load(&lib.save()).unwrap();
        assert_eq!(lib.conflicts(), conflicts);
        assert_eq!(lib.snapshot("trip").as_deref(), Some(ours));
        assert_eq!(lib.page_text_at("trip", &heads).as_deref(), Some(original));
        assert_eq!(lib.page_origin("trip").as_deref(), Some(original));
        let ids: Vec<_> = lib.base_lines("trip").into_iter().map(|l| l.id).collect();
        assert_eq!(ids, ["l8", "l1", "l2", "l3", "l5", "l6", "l7"]);
        assert!(lib.pick("trip", "l6", true));
        assert_eq!(lib.snapshot("trip").unwrap(), ours.replace("6", "7"));
        lib.reconcile("budget", "due = @trip.fare", None);
        assert_eq!(lib.base_lines("budget")[0].id, "l9");
    }

    #[test]
    fn saving_concurrent_appends_keeps_both_objects_even_with_the_same_line_id() {
        let mut merged = concurrent_appends();
        let (_, page) = merged.find_page("trip").unwrap();
        let list = merged.child(&page, "lines").unwrap();
        let lines = merged.line_refs(&list);
        assert_eq!(lines[1].id, lines[2].id);
        assert_ne!(lines[1].exid, lines[2].exid);
        let text = merged.snapshot("trip").unwrap();
        let heads = merged.heads();
        merged.reconcile("trip", &text, None);
        assert_eq!(merged.snapshot("trip").unwrap(), text);
        assert_eq!(merged.heads(), heads);

        let kept = format!("Trip\n{}", lines[2].text);
        merged.reconcile("trip", &kept, None);
        assert_eq!(merged.snapshot("trip").unwrap(), kept);
        assert_eq!(merged.line_refs(&list)[1].exid, lines[2].exid);
    }

    fn concurrent_appends() -> Library {
        let (bytes, _) = device("Trip");
        let mut a = Library::load(&bytes).unwrap();
        let mut b = Library::load(&bytes).unwrap();
        a.reconcile("trip", "Trip\nferry", None);
        b.reconcile("trip", "Trip\nhotel", None);
        a.union(b)
    }

    #[test]
    fn picking_the_second_concurrent_append_keeps_the_first_even_after_reload() {
        let mut lib = concurrent_appends();
        let before = lib.base_lines("trip");
        let first = &before[1].text;
        let bytes = lib.save();
        for local in ["milk", first] {
            let mut lib = Library::load(&bytes).unwrap();
            let ours = format!("Trip\n{first}\n{local}");
            let theirs = format!("Trip\n{first}\ntea");
            let conflicts = lib.reconcile("trip", &ours, Some(&theirs));
            assert_eq!(conflicts.len(), 1);
            assert_eq!(lib.snapshot("trip").unwrap(), ours);
            let saved = lib.save();
            for other in [false, true] {
                let mut opened = Library::load(&saved).unwrap();
                assert_eq!(opened.conflicts(), conflicts);
                assert!(opened.pick("trip", &conflicts[0].line_id, other));
                let opened = Library::load(&opened.save()).unwrap();
                assert_eq!(
                    opened.snapshot("trip").unwrap(),
                    if other { &theirs } else { &ours }.as_str()
                );
                assert!(opened.conflicts().is_empty());
                let after = opened.base_lines("trip");
                assert_eq!(after[1], before[1]);
                assert_eq!(after[2].exid, before[2].exid);
            }
        }
    }

    #[test]
    fn an_older_conflict_with_a_shared_id_uses_the_text_not_the_first_row() {
        let mut lib = concurrent_appends();
        let (_, page) = lib.find_page("trip").unwrap();
        let before = lib.base_lines("trip");
        let id = &before[2].id;
        lib.write_conflicts(&page, &[(id.clone(), before[2].text.clone(), "tea".into())]);
        let mut reopened = Library::load(&lib.save()).unwrap();
        assert!(reopened.pick("trip", id, true));
        assert_eq!(
            reopened.snapshot("trip").unwrap(),
            format!("Trip\n{}\ntea", before[1].text)
        );

        lib.doc
            .put(&before[1].exid, "text", before[2].text.as_str())
            .unwrap();
        let mut ambiguous = Library::load(&lib.save()).unwrap();
        let heads = ambiguous.heads();
        assert!(!ambiguous.pick("trip", id, true));
        assert_eq!(ambiguous.heads(), heads);
        assert_eq!(ambiguous.conflicts(), lib.conflicts());
    }

    #[test]
    fn concurrent_edits_to_both_appends_get_independent_choices() {
        let bytes = concurrent_appends().save();
        let mut a = Library::load(&bytes).unwrap();
        let mut b = Library::load(&bytes).unwrap();
        a.reconcile("trip", "Trip\ntin 3\njar 5", None);
        b.reconcile("trip", "Trip\ntin 7\njar 9", None);
        let mut merged = a.union(b);
        let conflicts = merged.conflicts();
        assert_eq!(conflicts.len(), 2);
        assert_ne!(conflicts[0].line_id, conflicts[1].line_id);
        let mut lib = Library::load(&merged.save()).unwrap();
        let first = lib.base_lines("trip")[1].clone();
        assert!(lib.pick("trip", &conflicts[1].line_id, true));
        assert_eq!(lib.base_lines("trip")[1], first);
        assert_eq!(lib.conflicts(), conflicts[..1]);
        assert!(lib.pick("trip", &conflicts[0].line_id, false));
        assert_eq!(
            lib.snapshot("trip").unwrap(),
            format!("Trip\n{}\n{}", conflicts[0].ours, conflicts[1].theirs)
        );
        assert!(lib.conflicts().is_empty());
    }

    #[test]
    fn a_missing_line_id_does_not_shift_the_neighbors() {
        let mut lib = Library::new();
        let text = "one\ntwo\nthree";
        lib.reconcile("trip", text, None);
        let before = lib.base_lines("trip");
        lib.doc.delete(&before[1].exid, "id").unwrap();

        lib.reconcile("trip", text, None);
        let after = lib.base_lines("trip");
        assert_eq!(lib.snapshot("trip").as_deref(), Some(text));
        assert_eq!(after[0].exid, before[0].exid);
        assert_eq!(after[2].exid, before[2].exid);
    }

    #[test]
    fn an_outside_edit_on_another_line_merges() {
        let mut lib = Library::new();
        lib.reconcile("trip", "# Trip Budget\nferry = 40", None);
        let conflicts = lib.reconcile(
            "trip",
            "# Trip Budget\nferry = 50",
            Some("# Trip Budget\nferry = 40\nmilk $3"),
        );
        assert!(conflicts.is_empty(), "{conflicts:?}");
        assert_eq!(
            lib.snapshot("trip").as_deref(),
            Some("# Trip Budget\nferry = 50\nmilk $3")
        );
    }

    #[test]
    fn checking_for_conflicts_reads_each_page_id_once() {
        let mut lib = Library::new();
        for i in 0..16 {
            lib.reconcile(&format!("page-{i}"), "fare = 4", None);
        }
        ID_READS.set(0);
        assert!(lib.conflicts().is_empty());
        assert_eq!(ID_READS.get(), 16);

        let other = Library::load(&lib.save()).unwrap();
        ID_READS.set(0);
        let lib = lib.union(other);
        assert_eq!(ID_READS.get(), 16);
        assert!(lib.conflicts().is_empty());
    }

    #[test]
    fn conflict_listing_skips_pages_that_cannot_be_picked_from_a_map() {
        let mut lib = Library::new();
        let pages = lib.doc.put_object(ROOT, "pages", ObjType::Map).unwrap();
        let page = lib.doc.put_object(&pages, "first", ObjType::Map).unwrap();
        lib.doc.put(&page, "id", "trip").unwrap();
        lib.write_conflicts(&page, &[("l1".into(), "10".into(), "20".into())]);
        let mut lib = Library::load(&lib.save()).unwrap();
        assert!(lib.page_ids().is_empty());
        assert!(lib.snapshot("trip").is_none());
        assert!(!lib.pick("trip", "l1", true));
        assert!(lib.conflicts().is_empty());
    }

    #[test]
    fn conflict_listing_and_picking_use_the_same_page_after_concurrent_inserts() {
        let bytes = Library::new().save();
        let mut a = Library::load(&bytes).unwrap();
        let mut b = Library::load(&bytes).unwrap();
        a.reconcile("trip", "fare = 1", None);
        b.reconcile("trip", "fare = 2", None);
        assert!(a.add_conflict_on("trip", "fare = 1", "fare = 3"));
        assert!(b.add_conflict_on("trip", "fare = 2", "fare = 4"));
        let mut lib = a.union(b);
        let visible = lib.snapshot("trip").unwrap();
        let choices = lib.conflicts();
        assert_eq!(choices.len(), 2);
        assert!(choices.iter().all(|c| c.ours == visible));
        assert!(lib.pick("trip", &choices[0].line_id, true));
        assert_eq!(lib.snapshot("trip").unwrap(), choices[0].theirs);
        assert!(lib.conflicts().is_empty());
    }

    #[test]
    fn conflict_choices_follow_page_and_line_order_across_picks_and_removal() {
        let mut lib = Library::new();
        lib.reconcile("trip", "fare = 1\nfood = 2", None);
        lib.reconcile("notes", "unchanged", None);
        lib.reconcile("bank", "OMACUS-LOCK/1\nbase", None);
        let locked = lib.reconcile("bank", "OMACUS-LOCK/1\nhere", Some("OMACUS-LOCK/1\nthere"));
        let lines = lib.reconcile("trip", "fare = 3\nfood = 4", Some("fare = 5\nfood = 6"));
        assert_eq!(lines.len(), 2);
        assert_eq!(locked.len(), 1);
        let mut lib = Library::load(&lib.save()).unwrap();
        assert_eq!(lib.conflicts(), [lines.clone(), locked.clone()].concat());
        assert!(lib.pick("trip", &lines[1].line_id, true));
        assert_eq!(lib.snapshot("trip").unwrap(), "fare = 3\nfood = 6");
        assert_eq!(lib.conflicts(), [lines[0].clone(), locked[0].clone()]);
        assert!(lib.remove_page("trip"));
        assert_eq!(lib.conflicts(), locked);
        assert!(lib.pick("bank", "body", false));
        assert_eq!(lib.snapshot("bank").unwrap(), "OMACUS-LOCK/1\nhere");
        assert!(lib.conflicts().is_empty());
    }

    #[test]
    fn the_same_line_keeps_both_until_someone_picks() {
        let mut lib = Library::new();
        lib.reconcile("trip", "ferry = 40", None);
        let conflicts = lib.reconcile("trip", "ferry = 50", Some("ferry = 60"));
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].ours, "ferry = 50");
        assert_eq!(conflicts[0].theirs, "ferry = 60");
        assert_eq!(lib.snapshot("trip").as_deref(), Some("ferry = 50"));
        let again = lib.conflicts();
        assert_eq!(again.len(), 1);
        assert!(lib.pick("trip", &again[0].line_id, true));
        assert_eq!(lib.snapshot("trip").as_deref(), Some("ferry = 60"));
        assert!(lib.conflicts().is_empty());
    }

    #[test]
    fn one_side_matching_the_last_write_takes_the_other() {
        let mut lib = Library::new();
        lib.reconcile("trip", "ferry = 40", None);
        let conflicts = lib.reconcile("trip", "ferry = 40", Some("ferry = 60"));
        assert!(conflicts.is_empty(), "{conflicts:?}");
        assert_eq!(lib.snapshot("trip").as_deref(), Some("ferry = 60"));
        let conflicts = lib.reconcile("trip", "milk $3", Some("ferry = 60"));
        assert!(conflicts.is_empty(), "{conflicts:?}");
        assert_eq!(lib.snapshot("trip").as_deref(), Some("milk $3"));
    }

    #[test]
    fn inserts_from_both_sides_stay_on_the_page() {
        let mut lib = Library::new();
        lib.reconcile("trip", "# Shared", None);
        let conflicts = lib.reconcile("trip", "# Shared\nfrom A", Some("# Shared\nfrom B"));
        assert!(conflicts.is_empty(), "{conflicts:?}");
        assert_eq!(
            lib.snapshot("trip").as_deref(),
            Some("# Shared\nfrom A\nfrom B")
        );
    }

    #[test]
    fn a_locked_page_is_not_split_into_lines() {
        let mut lib = Library::new();
        let base = "OMACUS-LOCK/1\na=1\n";
        lib.reconcile("secret", base, None);
        assert_eq!(lib.snapshot("secret").as_deref(), Some(base));
        let ours = "OMACUS-LOCK/1\na=2\n";
        let theirs = "OMACUS-LOCK/1\na=3\n";
        let conflicts = lib.reconcile("secret", ours, Some(theirs));
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].line_id, "body");
        assert_eq!(lib.snapshot("secret").as_deref(), Some(ours));
        assert!(!lib.snapshot("secret").unwrap().contains("a=3"));
        assert!(lib.pick("secret", "body", true));
        assert_eq!(lib.snapshot("secret").as_deref(), Some(theirs));
    }

    #[test]
    fn a_deleted_line_leaves_the_snapshot_and_stays_in_history() {
        let mut lib = Library::new();
        lib.reconcile("trip", "ferry = 40\nmilk $3", None);
        let heads = lib.heads();
        let conflicts = lib.reconcile("trip", "milk $3", Some("ferry = 40\nmilk $3"));
        assert!(conflicts.is_empty(), "{conflicts:?}");
        let snap = lib.snapshot("trip").unwrap();
        assert_eq!(snap, "milk $3");
        assert!(!snap.contains("ferry"));
        let old = lib.page_text_at("trip", &heads).unwrap();
        assert!(old.contains("ferry = 40"), "{old}");
        let bytes = lib.save();
        let mut loaded = Library::load(&bytes).unwrap();
        assert_eq!(loaded.snapshot("trip").as_deref(), Some("milk $3"));
        let old = loaded.page_text_at("trip", &heads).unwrap();
        assert!(old.contains("ferry = 40"), "{old}");
    }

    #[test]
    fn unrelated_documents_keep_both_pages() {
        let a = Library::new();
        let mut a = a;
        a.reconcile("trip", "ferry = 40", None);
        let mut b = Library::new();
        b.reconcile("trip", "ferry = 60", None);
        assert_ne!(a.doc_id(), b.doc_id());
        let union = a.union(b);
        let texts: Vec<_> = union
            .page_ids()
            .iter()
            .map(|id| union.snapshot(id).unwrap())
            .collect();
        assert_eq!(union.page_ids(), vec!["trip".to_string()], "{texts:?}");
        let text = texts.into_iter().next().unwrap();
        assert!(text.contains("ferry = 40"), "{text}");
        assert!(text.contains("ferry = 60"), "{text}");
        assert!(!text.contains("460"), "{text}");
        assert_eq!(union.vault(), "personal");
    }

    #[test]
    fn the_same_page_is_not_copied_when_a_device_rejoins() {
        let start = "Trip Budget\nferry = 40\n";
        let mut a = Library::new();
        a.reconcile("trip", start, None);
        a.note_written("trip", start);
        a.reconcile("trip", "Trip Budget\nferry = 40\nmilk $3\n", None);
        let mut b = Library::new();
        b.reconcile("trip", start, None);
        b.note_written("trip", start);
        b.reconcile("trip", "Trip Budget\nferry = 40\nbread $2\n", None);
        let (_doc, pages) = merge_libraries(
            &a.save(),
            &[("trip".into(), "Trip Budget\nferry = 40\nmilk $3\n".into())],
            &b.save(),
            &[("trip".into(), "Trip Budget\nferry = 40\nbread $2\n".into())],
        );
        let trips: Vec<_> = pages
            .iter()
            .filter(|(id, _)| id == "trip" || id.starts_with("trip-"))
            .collect();
        assert_eq!(trips.len(), 1, "{pages:?}");
        let text = &trips[0].1;
        assert!(text.contains("milk $3"), "{text}");
        assert!(text.contains("bread $2"), "{text}");
        assert_eq!(text.matches("ferry = 40").count(), 1, "{text}");
    }

    #[test]
    fn a_page_is_not_copied_when_the_first_saved_text_differs() {
        let mut a = Library::new();
        a.reconcile("trip", "ferry = 40\n", None);
        a.note_written("trip", "ferry = 40\n");
        let mut b = Library::new();
        b.reconcile("trip", "ferry = 40\nbread $2\n", None);
        b.note_written("trip", "ferry = 40\nbread $2\n");
        let (_doc, pages) = merge_libraries(
            &a.save(),
            &[("trip".into(), "ferry = 40\n".into())],
            &b.save(),
            &[("trip".into(), "ferry = 40\nbread $2\n".into())],
        );
        assert_eq!(pages.len(), 1, "{pages:?}");
        assert_eq!(pages[0].0, "trip");
        assert!(pages[0].1.contains("ferry = 40"), "{pages:?}");
        assert!(pages[0].1.contains("bread $2"), "{pages:?}");
    }

    #[test]
    fn two_pages_with_the_same_title_both_stay() {
        let trip = "# Trip Budget\nferry = 40\n";
        let groceries = "# Trip Budget\nmilk $3\n";
        let mut a = Library::new();
        a.reconcile("ex1", trip, None);
        a.note_written("ex1", trip);
        let mut b = Library::new();
        b.reconcile("ex2", groceries, None);
        b.note_written("ex2", groceries);
        let (_doc, pages) = merge_libraries(
            &a.save(),
            &[("ex1".into(), trip.into())],
            &b.save(),
            &[("ex2".into(), groceries.into())],
        );
        assert_eq!(pages.len(), 2, "{pages:?}");
        assert!(pages.iter().any(|(id, text)| id == "ex1" && text == trip));
        assert!(
            pages
                .iter()
                .any(|(id, text)| id == "ex2" && text == groceries)
        );
    }

    #[test]
    fn the_same_document_merges_different_lines_and_conflicts_one_line() {
        let mut origin = Library::new();
        origin.reconcile("trip", "ferry = 40", None);
        let bytes = origin.save();
        let mut a = Library::load(&bytes).unwrap();
        let mut b = Library::load(&bytes).unwrap();
        a.reconcile("trip", "ferry = 40\nmilk $3", None);
        b.reconcile("trip", "ferry = 50", None);
        let union = a.union(b);
        let text = union.snapshot("trip").unwrap();
        assert!(text.contains("milk $3"), "{text}");
        assert!(text.contains("ferry = 50"), "{text}");
        assert!(!text.contains("ferry = 40"), "{text}");

        let mut a = Library::load(&bytes).unwrap();
        let mut b = Library::load(&bytes).unwrap();
        a.reconcile("trip", "ferry = 50", None);
        b.reconcile("trip", "ferry = 60", None);
        let union = a.union(b);
        let conflicts = union.conflicts();
        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        let mut sides = [conflicts[0].ours.clone(), conflicts[0].theirs.clone()];
        sides.sort();
        assert_eq!(sides, ["ferry = 50", "ferry = 60"]);
        let snap = union.snapshot("trip").unwrap();
        assert!(snap == "ferry = 50" || snap == "ferry = 60", "{snap}");
        assert!(!snap.contains("460"), "{snap}");
    }

    fn device(text: &str) -> (Vec<u8>, Vec<(String, String)>) {
        let mut lib = Library::new();
        lib.reconcile("trip", text, None);
        lib.note_written("trip", text);
        let pages = vec![("trip".to_string(), text.to_string())];
        (lib.save(), pages)
    }

    fn edit(
        doc: &[u8],
        pages: &[(String, String)],
        text: &str,
    ) -> (Vec<u8>, Vec<(String, String)>) {
        let mut lib = Library::load(doc).unwrap();
        lib.reconcile("trip", text, None);
        lib.note_written("trip", text);
        let mut pages = pages.to_vec();
        pages[0].1 = text.to_string();
        (lib.save(), pages)
    }

    fn merged_trip(
        left: &(Vec<u8>, Vec<(String, String)>),
        right: &(Vec<u8>, Vec<(String, String)>),
    ) -> String {
        let (_doc, pages) = merge_libraries(&left.0, &left.1, &right.0, &right.1);
        pages.into_iter().find(|(id, _)| id == "trip").unwrap().1
    }

    #[test]
    fn a_replaced_page_does_not_bring_the_old_lines_back() {
        let sample = "# Trip Budget\nflights = $640\nhotel = 4 nights\n";
        let replaced = "# Trip Budget\nferry = 40\n";
        let a = device(sample);
        let b = device(sample);
        let a = edit(&a.0, &a.1, replaced);
        let text = merged_trip(&a, &b);
        assert!(text.contains("ferry = 40"), "{text}");
        assert!(!text.contains("flights"), "{text}");
        assert!(!text.contains("hotel"), "{text}");
        let other_way = merged_trip(&b, &a);
        assert_eq!(other_way, text);
    }

    #[test]
    fn a_delete_and_a_new_line_both_stay() {
        let sample = "ferry = 40\nmilk $3\n";
        let a = device(sample);
        let b = device(sample);
        let a = edit(&a.0, &a.1, "milk $3\n");
        let b = edit(&b.0, &b.1, "ferry = 40\nmilk $3\nbread $2\n");
        let text = merged_trip(&a, &b);
        assert!(text.contains("milk $3"), "{text}");
        assert!(text.contains("bread $2"), "{text}");
        assert!(!text.contains("ferry"), "{text}");
        let other_way = merged_trip(&b, &a);
        assert!(other_way.contains("milk $3"), "{other_way}");
        assert!(other_way.contains("bread $2"), "{other_way}");
        assert!(!other_way.contains("ferry"), "{other_way}");
    }

    #[test]
    fn the_same_document_drops_a_deleted_line_and_keeps_a_new_one() {
        let mut origin = Library::new();
        let sample = "ferry = 40\nmilk $3\n";
        origin.reconcile("trip", sample, None);
        origin.note_written("trip", sample);
        let bytes = origin.save();
        let pages = vec![("trip".to_string(), sample.to_string())];
        let a = edit(&bytes, &pages, "milk $3\n");
        let b = edit(&bytes, &pages, "ferry = 40\nmilk $3\nbread $2\n");
        assert_eq!(
            Library::load(&a.0).unwrap().doc_id(),
            Library::load(&b.0).unwrap().doc_id()
        );
        let text = merged_trip(&a, &b);
        assert!(text.contains("milk $3"), "{text}");
        assert!(text.contains("bread $2"), "{text}");
        assert!(!text.contains("ferry"), "{text}");
    }

    #[test]
    fn an_append_is_kept_when_the_document_is_still_the_previous_copy() {
        let base = "Harbor ledger\nferry = 40\n";
        let origin = device(base);
        let ahead = "Harbor ledger\nferry = 40\nbread $2\n";
        let local = (
            origin.0.clone(),
            vec![("trip".to_string(), ahead.to_string())],
        );
        let text = merged_trip(&local, &origin);
        assert!(text.contains("bread $2"), "{text}");
        assert!(text.contains("ferry = 40"), "{text}");
    }

    #[test]
    fn a_new_page_keeps_a_line_added_on_one_phone() {
        let mut origin = Library::new();
        origin.reconcile("welcome", "# Welcome to Omacus\nHotel ¥\n", None);
        origin.reconcile("examples", "# Groceries\nmilk $3.40\n", None);
        origin.reconcile("harbor", "", None);
        origin.reconcile("harbor", "Harbor ledger\nferry = 40\n", None);
        origin.note_written("harbor", "Harbor ledger\nferry = 40\n");
        origin.set_folders(&[]);
        let bytes = origin.save();
        let mut ahead = Library::load(&bytes).unwrap();
        let edited = "Harbor ledger\nferry = 40\nbread $2\n";
        ahead.reconcile("harbor", edited, None);
        ahead.note_written("harbor", edited);
        ahead.set_folders(&[]);
        let mut other = Library::load(&bytes).unwrap();
        other.set_folders(&[]);
        let pages = |text: &str| {
            vec![
                ("welcome".into(), "# Welcome to Omacus\nHotel ¥\n".into()),
                ("examples".into(), "# Groceries\nmilk $3.40\n".into()),
                ("harbor".into(), text.into()),
            ]
        };
        let (_doc, merged) = merge_libraries(
            &ahead.save(),
            &pages(edited),
            &other.save(),
            &pages("Harbor ledger\nferry = 40\n"),
        );
        let text = merged.into_iter().find(|(id, _)| id == "harbor").unwrap().1;
        assert!(text.contains("bread $2"), "{text}");
        assert!(text.contains("ferry = 40"), "{text}");
    }

    #[test]
    fn concurrent_appends_on_one_document_each_appear_once() {
        let mut origin = Library::new();
        let sample = "# Trip Budget\nferry = 40\n";
        origin.reconcile("trip", sample, None);
        origin.note_written("trip", sample);
        let bytes = origin.save();
        let pages = vec![("trip".to_string(), sample.to_string())];
        let a = edit(&bytes, &pages, "# Trip Budget\nferry = 40\ncake $5\n");
        let b = edit(&bytes, &pages, "# Trip Budget\nferry = 40\nbread $2\n");
        let text = merged_trip(&a, &b);
        assert_eq!(text.matches("cake $5").count(), 1, "{text}");
        assert_eq!(text.matches("bread $2").count(), 1, "{text}");
        assert_eq!(text.matches("ferry = 40").count(), 1, "{text}");
        let other = merged_trip(&b, &a);
        assert_eq!(other.matches("cake $5").count(), 1, "{other}");
        assert_eq!(other.matches("bread $2").count(), 1, "{other}");
    }

    #[test]
    fn an_append_after_a_blank_line_is_not_duplicated() {
        let sample = "# Trip Budget\n// Four nights, three currencies.\nflights = $640\nhotel = 4 nights * €120 in USD\nfood = ¥8,000 in USD\ntotal = sum\n";
        let mut origin = Library::new();
        origin.reconcile("trip", sample, None);
        origin.note_written("trip", sample);
        origin.reconcile("trip", "# Trip Budget\nferry = 40\n", None);
        origin.note_written("trip", "# Trip Budget\nferry = 40\n");
        let bytes = origin.save();
        let base = "# Trip Budget\nferry = 40\n";
        let pages = vec![("trip".to_string(), base.to_string())];
        // Control+End on a page that already ends with a newline, then a new line.
        let a = edit(&bytes, &pages, "# Trip Budget\nferry = 40\n\ncake $5\n");
        let b = edit(&bytes, &pages, "# Trip Budget\nferry = 40\n\nbread $2\n");
        let text = merged_trip(&a, &b);
        assert_eq!(text.matches("cake $5").count(), 1, "{text:?}");
        assert_eq!(text.matches("bread $2").count(), 1, "{text:?}");
        assert!(!text.contains("flights"), "{text:?}");

        // The other device then merges that result with its own copy.
        let (doc, pages) = merge_libraries(&b.0, &b.1, &a.0, &a.1);
        let again = merge_libraries(&a.0, &a.1, &doc, &pages);
        let text = again.1.into_iter().find(|(id, _)| id == "trip").unwrap().1;
        assert_eq!(text.matches("cake $5").count(), 1, "{text:?}");
        assert_eq!(text.matches("bread $2").count(), 1, "{text:?}");
    }

    #[test]
    fn merging_again_does_not_duplicate_a_line_already_brought_across() {
        let sample = "# Trip Budget\n// Four nights, three currencies.\nflights = $640\nhotel = 4 nights * €120 in USD\nfood = ¥8,000 in USD\ntotal = sum\n";
        let ferry = "# Trip Budget\nferry = 40\n";
        let a = device(sample);
        let b = device(sample);
        let a = edit(&a.0, &a.1, ferry);
        let b = edit(&b.0, &b.1, ferry);
        let a = edit(&a.0, &a.1, "# Trip Budget\nferry = 40\n\ncake $5\n");
        let b = edit(&b.0, &b.1, "# Trip Budget\nferry = 40\n\nbread $2\n");
        let (doc, pages) = merge_libraries(&b.0, &b.1, &a.0, &a.1);
        let once = pages.iter().find(|(id, _)| id == "trip").unwrap().1.clone();
        assert_eq!(once.matches("cake $5").count(), 1, "{once:?}");
        assert_eq!(once.matches("bread $2").count(), 1, "{once:?}");
        assert!(!once.contains("flights"), "{once:?}");
        let (_doc, again_pages) = merge_libraries(&a.0, &a.1, &doc, &pages);
        let again = again_pages
            .into_iter()
            .find(|(id, _)| id == "trip")
            .unwrap()
            .1;
        assert_eq!(again.matches("cake $5").count(), 1, "{again:?}");
        assert_eq!(again.matches("bread $2").count(), 1, "{again:?}");
        assert!(again.contains("ferry = 40"), "{again:?}");
        assert!(!again.contains("flights"), "{again:?}");
    }

    #[test]
    fn a_folder_loop_is_broken_and_a_third_level_is_refused() {
        let mut lib = Library::new();
        lib.set_folders(&[
            FolderSeed {
                id: "a".into(),
                name: "A".into(),
                parent: None,
            },
            FolderSeed {
                id: "b".into(),
                name: "B".into(),
                parent: None,
            },
            FolderSeed {
                id: "c".into(),
                name: "C".into(),
                parent: None,
            },
        ]);
        assert!(lib.set_parent("a", Some("b")));
        assert!(!lib.set_parent("b", Some("a")));
        assert_eq!(lib.parent_of("b"), None);
        assert_eq!(lib.parent_of("a").as_deref(), Some("b"));
        // `a` is already nested, so `c` inside `a` would be a third level.
        assert!(!lib.set_parent("c", Some("a")));
        assert_eq!(lib.parent_of("c"), None);
        assert!(lib.set_parent("c", Some("b")));
        assert_eq!(lib.parent_of("c").as_deref(), Some("b"));
        assert!(lib.depth_of("c") <= MAX_FOLDER_DEPTH);
    }

    #[test]
    fn loading_a_loop_clears_it() {
        let mut lib = Library::new();
        lib.insert_folder("a", "A");
        lib.insert_folder("b", "B");
        lib.write_parent("a", Some("b"));
        lib.write_parent("b", Some("a"));
        let bytes = lib.save();
        let loaded = Library::load(&bytes).unwrap();
        let a = loaded.parent_of("a");
        let b = loaded.parent_of("b");
        assert!(a.is_none() || b.is_none(), "a={a:?} b={b:?}");
    }
}
