use super::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Views {
    pub inline: HashMap<String, bool>,
    pub alphabetical: HashSet<String>,
}

pub enum Organization<'a> {
    Create {
        name: &'a str,
        parent: Option<&'a str>,
        page: Option<&'a str>,
    },
    Rename(&'a str, &'a str),
    Move(&'a str, Option<&'a str>),
    Remove(&'a str),
}

pub struct LayoutUndo {
    before: Vec<Node>,
    after: Vec<Node>,
    pub moved: Vec<String>,
}

fn children<'a>(nodes: &'a [Node], parent: Option<&str>) -> Option<&'a [Node]> {
    let Some(parent) = parent else {
        return Some(nodes);
    };
    nodes.iter().find_map(|node| match node {
        Node::Folder {
            id,
            children: entries,
            ..
        } if id == parent => Some(entries.as_slice()),
        Node::Folder {
            children: entries, ..
        } => children(entries, Some(parent)),
        _ => None,
    })
}

impl Store {
    pub fn save_views(&mut self, views: Views) -> Result<(), String> {
        let before = std::mem::replace(&mut self.views, views);
        if let Err(error) = self.write_state() {
            self.views = before;
            return Err(format!("Couldn't save this view. {error}"));
        }
        Ok(())
    }

    pub(super) fn sort_view(&self, tree: &mut [Node]) {
        let titles: HashMap<_, _> = self.sheets.iter().map(|s| (&s.id, s.heading())).collect();
        fn walk(nodes: &mut [Node], views: &Views, titles: &HashMap<&String, String>) {
            for node in nodes {
                if let Node::Folder {
                    id,
                    children,
                    collapsed: false,
                    ..
                } = node
                {
                    if views.alphabetical.contains(id) {
                        children.sort_by_cached_key(|item| match item {
                            Node::Page { id } => {
                                titles.get(id).map(|t| t.to_lowercase()).unwrap_or_default()
                            }
                            Node::Folder { name, .. } => name.to_lowercase(),
                        });
                    }
                    walk(children, views, titles);
                }
            }
        }
        walk(tree, &self.views, &titles);
    }

    pub fn contents(&self, id: &str) -> &[Node] {
        children(&self.tree, Some(id)).unwrap_or_default()
    }

    pub fn check_name(
        &self,
        parent: Option<&str>,
        name: &str,
        except: Option<&str>,
    ) -> Result<(), String> {
        let key = name.trim().to_lowercase();
        if key.is_empty() || name.contains(['\n', '\r']) {
            return Err("Enter a folder name on one line.".into());
        }
        if !self.can_nest_folder(parent) {
            return Err("Choose an existing folder at the top level.".into());
        }
        if children(&self.tree, parent).unwrap_or_default().iter().any(|n| {
            matches!(n, Node::Folder { id, name, .. } if Some(id.as_str()) != except && name.trim().to_lowercase() == key)
        }) {
            return Err(format!("There’s already a folder named “{}” here.", name.trim()));
        }
        Ok(())
    }

    pub fn check_destination(&self, id: &str, parent: Option<&str>) -> Result<(), String> {
        if locate(&self.tree, id).is_none() || children(&self.tree, parent).is_none() {
            return Err("This page or folder is no longer here.".into());
        }
        if let Some(name) = self.folder_name(id) {
            self.check_name(parent, &name, Some(id))?;
        }
        if self.folder_of(id).and_then(|p| self.covering_folder(&p))
            != parent.and_then(|p| self.covering_folder(p))
        {
            return Err("That move would change folder password protection. Choose a location with the same protection.".into());
        }
        Ok(())
    }

    pub fn check_removal(&self, id: &str) -> Result<(), String> {
        if self.folder_lock(id).is_some() {
            return Err(
                "Removing this folder would remove its password. Manage the password first.".into(),
            );
        }
        let parent = self.folder_of(id);
        let mut promoted = HashSet::new();
        for child in self.contents(id) {
            if let Node::Folder { name, .. } = child {
                self.check_name(parent.as_deref(), name, Some(id))?;
                if !promoted.insert(name.trim().to_lowercase()) {
                    return Err("Two subfolders have the same name. Rename one first.".into());
                }
            }
        }
        Ok(())
    }

    fn move_checked(&mut self, id: &str, parent: Option<&str>) -> Result<(), String> {
        self.check_destination(id, parent)?;
        if self.idx(id).is_none()
            || !self.move_item(id, parent, if parent.is_some() { 0 } else { usize::MAX })
        {
            return Err("Couldn’t move the page. Check its folder and password.".into());
        }
        self.expand_to(id);
        Ok(())
    }

    fn change_layout(&mut self, change: Organization<'_>) -> Result<Vec<String>, String> {
        match change {
            Organization::Create { name, parent, page } => {
                self.check_name(parent, name, None)?;
                if self.needs_unlock(parent).is_some() {
                    return Err("Unlock the parent folder first.".into());
                }
                let id = self
                    .create_folder(parent)
                    .ok_or("Couldn’t create this folder.")?;
                self.rename_folder(&id, name);
                if let Some(parent) = parent {
                    self.expand_folder(parent);
                }
                if let Some(page) = page {
                    self.move_checked(page, Some(&id))?;
                    return Ok(vec![page.to_owned()]);
                }
            }
            Organization::Rename(id, name) => {
                self.check_name(self.folder_of(id).as_deref(), name, Some(id))?;
                if self.folder_name(id).is_none() {
                    return Err("This folder is no longer here.".into());
                }
                self.rename_folder(id, name);
            }
            Organization::Move(page, parent) => {
                self.move_checked(page, parent)?;
                return Ok(vec![page.to_owned()]);
            }
            Organization::Remove(id) => {
                self.check_removal(id)?;
                let Some((parent, at, Node::Folder { children, .. })) =
                    take_node(&mut self.tree, id)
                else {
                    return Err("This folder is no longer here.".into());
                };
                let moved = children
                    .iter()
                    .filter_map(|n| match n {
                        Node::Page { id } => Some(id.clone()),
                        _ => None,
                    })
                    .collect();
                child_list(&mut self.tree, parent.as_deref())
                    .ok_or("The destination has changed.")?
                    .splice(at..at, children);
                return Ok(moved);
            }
        }
        Ok(vec![])
    }

    pub fn organize(&mut self, change: Organization<'_>) -> Result<LayoutUndo, String> {
        let before = self.tree.clone();
        let dirty = self.state_dirty;
        let result = self.change_layout(change).and_then(|moved| {
            self.write_state()
                .map_err(|e| format!("Couldn’t save the change. {e}"))?;
            Ok(moved)
        });
        match result {
            Ok(moved) => {
                self.state_dirty = true;
                Ok(LayoutUndo {
                    before,
                    after: self.tree.clone(),
                    moved,
                })
            }
            Err(error) => {
                self.tree = before;
                self.align_sheets();
                self.state_dirty = dirty;
                Err(error)
            }
        }
    }

    pub fn undo_layout(&mut self, undo: &LayoutUndo) -> Result<(), String> {
        if self.tree != undo.after {
            return Err("Pages or folders have changed. Nothing was undone.".into());
        }
        self.tree.clone_from(&undo.before);
        self.align_sheets();
        if let Err(error) = self.write_state() {
            self.tree.clone_from(&undo.after);
            self.align_sheets();
            return Err(format!("Couldn’t undo the change. {error}"));
        }
        self.state_dirty = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Organization::*;

    fn folder(store: &mut Store, name: &str, parent: Option<&str>) -> String {
        let id = store.create_folder(parent).unwrap();
        store.rename_folder(&id, name);
        id
    }

    #[test]
    fn combined_move_has_one_guarded_undo_without_rolling_back_text() {
        let mut store = Store::load_in(None, "# Budget\n1");
        let page = store.current().id.clone();
        store.new_sheet("# Budget\n2");
        let active = store.current().id.clone();
        let original = store.tree.clone();
        let create = || Create {
            name: " Quotes ",
            parent: None,
            page: Some(&page),
        };
        let undo = store.organize(create()).unwrap();
        assert_eq!(store.current().id, active);
        let dest = store.folder_of(&page).unwrap();
        assert_eq!(store.folder_name(&dest).unwrap(), "Quotes");
        store.current().text.push_str(" + 42");
        store.undo_layout(&undo).unwrap();
        assert_eq!(store.tree, original);
        assert_eq!(store.current().text, "# Budget\n2 + 42");
        let undo = store.organize(create()).unwrap();
        let dest = store.folder_of(&page).unwrap();
        store.new_sheet_in(Some(&dest), "# Keep this");
        assert!(store.undo_layout(&undo).is_err());
        assert_eq!(store.pages_in_folder(&dest).len(), 2);
        assert_eq!(store.current().text, "# Keep this");
    }

    #[test]
    fn remove_promotes_one_level_without_trash_or_sibling_collisions() {
        let mut store = Store::load_in(None, "# Home");
        let outer = folder(&mut store, "Projects", None);
        let inner = folder(&mut store, "Trips", Some(&outer));
        store.new_sheet_in(Some(&inner), "# Trip");
        let trip = store.current().id.clone();
        store.new_sheet_in(Some(&outer), "# Fare");
        let fare = store.current().id.clone();
        let other = folder(&mut store, "trips", None);
        let original = store.tree.clone();
        assert!(store.organize(Remove(&outer)).is_err());
        assert!(store.organize(Rename(&other, "  PROJECTS  ")).is_err());
        for (name, parent) in [
            ("", None),
            (" ", None),
            ("trips", Some(outer.as_str())),
            ("Deep", Some(inner.as_str())),
            ("Gone", Some("missing")),
        ] {
            assert!(
                store
                    .organize(Create {
                        name,
                        parent,
                        page: None
                    })
                    .is_err()
            );
        }
        assert_eq!(store.tree, original);
        store.organize(Rename(&other, "2025")).unwrap();
        let undo = store.organize(Remove(&outer)).unwrap();
        assert_eq!(store.folder_of(&trip).as_ref(), Some(&inner));
        assert!(store.folder_of(&inner).is_none());
        assert!(store.folder_of(&fare).is_none());
        assert_eq!(store.current().id, fare);
        assert!(store.deleted.is_none());
        store.undo_layout(&undo).unwrap();
        assert_eq!(store.folder_of(&inner).as_ref(), Some(&outer));
        assert_eq!(store.folder_of(&fare).as_ref(), Some(&outer));
        let undo = store.organize(Remove(&inner)).unwrap();
        assert_eq!(store.folder_of(&trip).as_ref(), Some(&outer));
        store.undo_layout(&undo).unwrap();
        assert_eq!(store.folder_of(&trip).as_ref(), Some(&inner));
    }

    #[test]
    fn local_views_survive_reload_without_mutating_shared_or_manual_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = Some(dir.path().to_owned());
        let mut store = Store::load_in(root.clone(), "# First");
        let outer = folder(&mut store, "Plans", None);
        store.new_sheet_in(Some(&outer), "# A");
        let a = store.current().id.clone();
        store.new_sheet_in(Some(&outer), "# Z");
        let z = store.current().id.clone();
        let nested = folder(&mut store, "B", Some(&outer));
        store.new_sheet_in(Some(&nested), "# D");
        let d = store.current().id.clone();
        store.new_sheet_in(Some(&nested), "# E");
        let e = store.current().id.clone();
        store.save().unwrap();
        let manual = store.side_entries();
        let shared = store.structural_state(&serde_json::Value::Null);
        let mut views = store.views.clone();
        views.alphabetical.insert(outer.clone());
        views.inline.insert(z.clone(), true);
        store.save_views(views).unwrap();
        assert_eq!(store.structural_state(&serde_json::Value::Null), shared);
        let mut reopened = Store::load_in(root, "");
        assert_eq!(reopened.views.inline.get(&z), Some(&true));
        assert_eq!(reopened.views.inline.get(&a), None);
        let rows: Vec<_> = reopened
            .side_entries()
            .into_iter()
            .map(|entry| match entry.kind {
                SideKind::Page { id } | SideKind::Folder { id, .. } => id,
            })
            .collect();
        assert_eq!(rows[..6], [outer, a, nested, e, d, z]);
        reopened.save_views(Views::default()).unwrap();
        assert_eq!(reopened.side_entries(), manual);
    }

    #[test]
    fn failed_writes_restore_the_layout_and_leave_the_draft_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::load_in(Some(dir.path().to_owned()), "# Draft");
        let page = store.current().id.clone();
        let original = store.tree.clone();
        let state = dir.path().join("state.json");
        let _ = std::fs::remove_file(&state);
        std::fs::create_dir(&state).unwrap();
        let change = || Create {
            name: "Next",
            parent: None,
            page: Some(&page),
        };
        assert!(store.organize(change()).is_err());
        assert_eq!(store.tree, original);
        let mut views = Views::default();
        views.inline.insert(page.clone(), true);
        assert!(store.save_views(views).is_err());
        assert!(store.views.inline.is_empty());
        assert_eq!(store.current().text, "# Draft");
        std::fs::remove_dir(state).unwrap();
        store.organize(change()).unwrap();
        assert_eq!(store.folders().len(), 1);
    }

    #[test]
    fn a_failed_trash_move_does_not_discard_drafts_or_drop_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::load_in(Some(dir.path().to_owned()), "# Home");
        let id = folder(&mut store, "Quotes", None);
        store.new_sheet_in(Some(&id), "# Last");
        let last = store.current().id.clone();
        store.new_sheet_in(Some(&id), "# Draft\n18 * 24");
        let first = store.current().id.clone();
        std::fs::create_dir_all(dir.path().join("trash").join(format!("{last}.txt"))).unwrap();
        assert!(store.delete_folder(&id).is_none());
        assert_eq!(store.pages_in_folder(&id), vec![first.clone(), last]);
        assert_eq!(store.current().id, first);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("pages").join(format!("{first}.txt"))).unwrap(),
            "# Draft\n18 * 24"
        );
    }

    #[test]
    fn organizing_cannot_strip_or_silently_change_folder_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::load_in(Some(dir.path().to_owned()), "# Home");
        let home = store.current().id.clone();
        let private = folder(&mut store, "Protected", None);
        store.lock_folder(&private, "sample passphrase").unwrap();
        store.new_sheet_in(Some(&private), "# Quiet workshop");
        let inside = store.current().id.clone();
        let original = store.tree.clone();
        assert!(store.organize(Remove(&private)).is_err());
        assert!(store.organize(Move(&inside, None)).is_err());
        assert!(store.organize(Move(&home, Some(&private))).is_err());
        assert!(
            store
                .organize(Create {
                    name: "New",
                    parent: None,
                    page: Some(&inside)
                })
                .is_err()
        );
        assert_eq!(store.tree, original);
        store.save().unwrap();
        store.lock_now();
        assert!(store.concealed(&inside));
        assert!(!store.new_sheet_in(Some(&private), "# Never saved"));
        assert!(store.organize(Remove(&private)).is_err());
        assert!(
            !std::fs::read_to_string(dir.path().join("state.json"))
                .unwrap()
                .to_lowercase()
                .contains("quiet")
        );
        store.unlock_folder(&private, "sample passphrase").unwrap();
        assert_eq!(store.current().text, "# Quiet workshop");
    }
}
