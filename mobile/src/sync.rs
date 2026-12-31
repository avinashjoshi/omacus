//! Foreground sync for a serial native owner. No file, network or C ABI policy here.

use std::collections::{BTreeMap, HashSet};

use omacus_doc::{Library, is_sealed};
use omacus_engine::sync_keys::{
    ChainOrder, DeviceChain, PageMember, PageSet, ServerView, SyncKeyError, account_fingerprint,
    open_device_store, trust_signature,
};
use omacus_engine::sync_objects::{Incoming, Slot, is_v2};
use omacus_sync_web::desk::{Desk, b64_decode, b64_encode, decode_hex_id, hex};
use omacus_sync_web::invite;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Offline,
    Waiting,
    Mismatch,
    Rejected,
    Invalid,
    Stale,
    Conflict,
    NeedsReview,
    Http(u16),
}

type Result<T> = std::result::Result<T, Error>;

impl From<SyncKeyError> for Error {
    fn from(_: SyncKeyError) -> Self {
        Self::Invalid
    }
}

pub struct Request {
    pub method: &'static str,
    pub path: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

pub type Relay<'a> = dyn FnMut(Request) -> Result<(u16, Value)> + 'a;

fn send(
    relay: &mut Relay<'_>,
    desk: Option<&Desk>,
    method: &'static str,
    path: &str,
    body: Option<Value>,
    extra: Option<(&'static str, String)>,
) -> Result<Value> {
    let mut headers = Vec::new();
    let body = match body {
        Some(value) => {
            headers.push(("Content-Type", "application/json".into()));
            value.to_string().into_bytes()
        }
        None => Vec::new(),
    };
    if let Some(desk) = desk {
        let auth = desk.sign_request(method, path, &body)?;
        headers.extend([
            ("X-Omacus-Device", auth.device),
            ("X-Omacus-Time", auth.time),
            ("X-Omacus-Nonce", auth.nonce),
            ("X-Omacus-Signature", auth.signature),
        ]);
    }
    headers.extend(extra);
    let (status, reply) = relay(Request {
        method,
        path: path.into(),
        headers,
        body,
    })?;
    match status {
        200..=299 => Ok(reply),
        409 if method == "PUT" => Err(Error::Stale),
        _ => Err(Error::Http(status)),
    }
}

fn field(value: &Value, name: &str) -> Result<Vec<u8>> {
    Ok(b64_decode(value[name].as_str().ok_or(Error::Invalid)?)?)
}

fn revision(value: &Value) -> Result<u64> {
    value["revision"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or(Error::Invalid)
}

fn hex_id(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_hexdigit())
}

pub struct Pairing {
    desk: Desk,
    account: [u8; 32],
    id: String,
    proof: Zeroizing<String>,
}

impl Pairing {
    pub fn request(relay: &mut Relay<'_>, code: &str, name: &str) -> Result<Self> {
        let secret = Zeroizing::new(invite::decode_code(code).ok_or(Error::Invalid)?);
        let desk = Desk::start_join()?;
        let device = desk.public_device();
        let proof = Zeroizing::new(b64_encode(&invite::proof(&*secret, &device)));
        let body = json!({
            "code": invite::encode_code(&secret), "device": b64_encode(&device),
            "proof": proof.as_str(), "name": name,
        });
        let reply = send(relay, None, "POST", "/v1/join", Some(body), None)?;
        let account = reply["account"]
            .as_str()
            .filter(|s| hex_id(s, 64))
            .ok_or(Error::Invalid)?;
        let id = reply["id"]
            .as_str()
            .filter(|s| hex_id(s, 16))
            .ok_or(Error::Invalid)?;
        let mut key = [0; 32];
        key[..16].copy_from_slice(&decode_hex_id(&account[..32])?);
        key[16..].copy_from_slice(&decode_hex_id(&account[32..])?);
        Ok(Self {
            desk,
            account: key,
            id: id.into(),
            proof,
        })
    }

    pub fn numbers(&self) -> String {
        self.desk.pairing_code()
    }

    pub fn four_words(&self) -> String {
        account_fingerprint(&self.account).join(" ")
    }

    pub fn approved(&self, relay: &mut Relay<'_>) -> Result<bool> {
        Ok(self.decision(relay)?.is_some())
    }

    fn decision(&self, relay: &mut Relay<'_>) -> Result<Option<Value>> {
        if self.id.is_empty() {
            return Err(Error::Invalid);
        }
        let path = format!("/v1/mailboxes/{}/requests/{}", hex(&self.account), self.id);
        let reply = send(
            relay,
            None,
            "GET",
            &path,
            None,
            Some(("X-Omacus-Proof", self.proof.to_string())),
        )?;
        if field(&reply, "device")? != self.desk.public_device() {
            return Err(Error::Mismatch);
        }
        match reply["state"].as_str() {
            Some("pending") => Ok(None),
            Some("approved") => Ok(Some(reply)),
            _ => Err(Error::Rejected),
        }
    }

    pub fn confirm(
        &mut self,
        relay: &mut Relay<'_>,
        numbers: &str,
        words: &str,
        offline: &[u8],
        chosen: &[&str],
    ) -> Result<Session> {
        if self.numbers() != numbers || self.four_words() != words {
            return Err(Error::Mismatch);
        }
        let pending = selection(offline, chosen)?;
        let path = format!("/v1/mailboxes/{}", hex(&self.account));
        let reply = self.decision(relay)?.ok_or(Error::Waiting)?;
        let (rev, record) = mailbox(relay, &self.desk, &path)?;
        let view = ServerView::parse(&record)?;
        let chain = field(&reply, "chain")?;
        if view.account != self.account || view.chain.to_bytes() != chain {
            return Err(Error::Mismatch);
        }
        trust_signature(&view, true)?;
        self.desk.confirm_link();
        let plan = self
            .desk
            .approval_plan(&chain, &field(&reply, "wrap")?, &record)?;
        let objects = fetch(relay, &self.desk, &path, &plan.want)?;
        let (packed, slots) = self.desk.approval_finish(&record, &objects)?;
        let remote = checked_pages(&packed, &slots)?;
        check_new(&remote, pending.keys())?;
        Ok(Session(State {
            version: 1,
            device: Zeroizing::new(self.desk.export_local()?),
            revision: rev,
            base: remote.pages.into_iter().collect(),
            pending,
            approval: Some(std::mem::take(&mut self.id)),
        }))
    }
}

type Pages = BTreeMap<String, String>;

fn selection(offline: &[u8], chosen: &[&str]) -> Result<Pages> {
    let book = Library::load_saved(offline).map_err(|_| Error::Invalid)?;
    if book.vault_json().is_some()
        || !book.conflicts().is_empty()
        || !book.folders().is_empty()
        || !book.places().is_empty()
    {
        return Err(Error::NeedsReview);
    }
    let mut pending = Pages::new();
    for &id in chosen {
        let text = book.snapshot(id).ok_or(Error::Invalid)?;
        if !super::valid_id(id) || is_sealed(&text) || pending.insert(id.into(), text).is_some() {
            return Err(Error::Invalid);
        }
    }
    Ok(pending)
}

fn mailbox(relay: &mut Relay<'_>, desk: &Desk, path: &str) -> Result<(u64, Vec<u8>)> {
    let reply = send(relay, Some(desk), "GET", path, None, None)?;
    let record = field(&reply, "record")?;
    if !is_v2(&record) {
        return Err(Error::NeedsReview);
    }
    Ok((revision(&reply)?, record))
}

fn fetch(
    relay: &mut Relay<'_>,
    desk: &Desk,
    path: &str,
    want: &[[u8; 16]],
) -> Result<Vec<Incoming>> {
    if want.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<_> = want.iter().map(|id| hex(id)).collect();
    let reply = send(
        relay,
        Some(desk),
        "POST",
        &format!("{path}/objects"),
        Some(json!({"ids": ids})),
        None,
    )?;
    reply["objects"]
        .as_array()
        .ok_or(Error::Invalid)?
        .iter()
        .map(|row| {
            let id = row["id"]
                .as_str()
                .filter(|s| hex_id(s, 32))
                .ok_or(Error::Invalid)?;
            Ok(Incoming {
                id: decode_hex_id(id)?,
                revision: revision(row)?,
                body: field(row, "body")?,
            })
        })
        .collect()
}

fn checked_pages(packed: &[u8], slots: &[Slot]) -> Result<PageSet> {
    let set = PageSet::from_bytes(packed)?;
    for slot in slots {
        if slot.page_id.is_empty() {
            let shared: Value = serde_json::from_slice(&slot.doc).map_err(|_| Error::Invalid)?;
            if shared["sidebar"]
                .as_array()
                .ok_or(Error::Invalid)?
                .iter()
                .any(|row| !row["lock"].is_null())
                || shared["trash"]
                    .as_array()
                    .ok_or(Error::Invalid)?
                    .iter()
                    .any(|row| {
                        row["gone"] != true && set.pages.iter().any(|(id, _)| row["id"] == *id)
                    })
            {
                return Err(Error::NeedsReview);
            }
        } else {
            let doc = Library::load_saved(&slot.doc).map_err(|_| Error::Invalid)?;
            if !doc.conflicts().is_empty() {
                return Err(Error::NeedsReview);
            }
        }
    }
    for (id, text) in &set.pages {
        if !super::valid_id(id)
            || is_sealed(text)
            || !set.meta.in_vault(id)
            || set.meta.tombstones.iter().any(|row| row.id == *id)
        {
            return Err(Error::NeedsReview);
        }
    }
    Ok(set)
}

fn check_new<'a>(set: &PageSet, ids: impl Iterator<Item = &'a String>) -> Result<()> {
    let ids: HashSet<_> = ids.map(String::as_str).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let book = Library::load_saved(&set.doc).map_err(|_| Error::Invalid)?;
    if set.pages.iter().any(|(id, _)| ids.contains(id.as_str()))
        || set
            .meta
            .membership
            .iter()
            .any(|row| ids.contains(row.id.as_str()))
        || set
            .meta
            .tombstones
            .iter()
            .any(|row| ids.contains(row.id.as_str()))
        || book
            .folders()
            .iter()
            .any(|row| ids.contains(row.id.as_str()))
    {
        return Err(Error::NeedsReview);
    }
    if let Some(json) = book.vault_json() {
        let shared: Value = serde_json::from_str(&json).map_err(|_| Error::Invalid)?;
        for key in ["sidebar", "handles", "trash", "purgedTrash"] {
            for row in shared[key].as_array().into_iter().flatten() {
                let id = row
                    .as_str()
                    .or_else(|| row["id"].as_str())
                    .ok_or(Error::Invalid)?;
                if ids.contains(id) {
                    return Err(Error::NeedsReview);
                }
            }
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    version: u8,
    device: Zeroizing<Vec<u8>>,
    revision: u64,
    base: Pages,
    pending: Pages,
    approval: Option<String>,
}

pub struct Session(State);
pub struct Checkpoint(Zeroizing<Vec<u8>>);

impl Checkpoint {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Session {
    pub fn has_pending_changes(&self) -> bool {
        self.0.approval.is_some() || !self.0.pending.is_empty()
    }

    pub fn checkpoint(&self) -> Result<Checkpoint> {
        let bytes = serde_json::to_vec(&self.0).map_err(|_| Error::Invalid)?;
        Ok(Checkpoint(Zeroizing::new(bytes)))
    }

    pub fn reopen(bytes: &[u8]) -> Result<Self> {
        let saved: State = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        if saved.version != 1
            || saved.revision == 0
            || saved.approval.as_ref().is_some_and(|id| !hex_id(id, 16))
            || saved
                .base
                .iter()
                .chain(&saved.pending)
                .any(|(id, text)| !super::valid_id(id) || is_sealed(text))
            || !Desk::import_local(&saved.device)?.member()
        {
            return Err(Error::Invalid);
        }
        Ok(Self(saved))
    }

    pub fn page_ids(&self) -> impl Iterator<Item = &str> {
        self.0
            .base
            .keys()
            .chain(
                self.0
                    .pending
                    .keys()
                    .filter(|id| !self.0.base.contains_key(*id)),
            )
            .map(String::as_str)
    }

    pub fn page(&self, id: &str) -> Option<&str> {
        self.0
            .pending
            .get(id)
            .or_else(|| self.0.base.get(id))
            .map(String::as_str)
    }

    pub fn edit(&mut self, id: &str, text: &str) -> Result<()> {
        if self.page(id).is_none() || is_sealed(text) {
            return Err(Error::Invalid);
        }
        if self.0.base.get(id).is_some_and(|base| base == text) {
            self.0.pending.remove(id);
        } else {
            self.0.pending.insert(id.into(), text.into());
        }
        Ok(())
    }

    pub fn sync(&mut self, relay: &mut Relay<'_>) -> Result<()> {
        let next = match self.exchange(relay) {
            Err(Error::Stale) => self.exchange(relay)?,
            result => result?,
        };
        self.0 = next;
        Ok(())
    }

    fn exchange(&self, relay: &mut Relay<'_>) -> Result<State> {
        let mut desk = Desk::import_local(&self.0.device)?;
        let path = format!(
            "/v1/mailboxes/{}",
            desk.account_hex().ok_or(Error::Invalid)?
        );
        let (mut rev, record) = mailbox(relay, &desk, &path)?;
        if rev < self.0.revision {
            return Err(Error::Invalid);
        }
        let previous = DeviceChain::from_bytes(&open_device_store(&self.0.device)?.chain)?;
        let view = ServerView::parse(&record)?;
        if !matches!(
            view.chain.compared_with(&previous),
            ChainOrder::Same | ChainOrder::Newer
        ) {
            return Err(Error::NeedsReview);
        }
        let (_, want) = desk.wanted_objects(&record, &[])?;
        let objects = fetch(relay, &desk, &path, &want)?;
        let opened = desk.open_library(&record, &objects, &[], &[])?;
        if !opened.member || !opened.replace || opened.combine {
            return Err(Error::NeedsReview);
        }
        let mut set = checked_pages(&opened.packed, &opened.slots)?;
        if let Some(id) = &self.0.approval {
            match send(
                relay,
                Some(&desk),
                "POST",
                &format!("{path}/requests/{id}"),
                Some(json!({"done":true})),
                None,
            ) {
                Ok(_) | Err(Error::Http(404)) => {}
                Err(error) => return Err(error),
            }
        }
        let changed = self.apply(&mut set)?;
        if changed || opened.republish {
            set.retain_vault();
            let plan = desk.seal_library(&set.to_bytes()?, &opened.slots)?;
            if !plan.drop_ids.is_empty()
                || plan.objects.iter().any(|o| {
                    opened
                        .slots
                        .iter()
                        .any(|slot| slot.page_id.is_empty() && slot.object_id == o.id)
                })
            {
                return Err(Error::NeedsReview);
            }
            let objects: Vec<_> = plan
                .objects
                .iter()
                .map(|o| json!({"id": hex(&o.id), "body": b64_encode(&o.body), "base": o.base}))
                .collect();
            let body = json!({
                "revision": rev, "record": b64_encode(&desk.library_record()?),
                "objects": objects, "drop": [],
            });
            let reply = send(
                relay,
                Some(&desk),
                "PUT",
                &path,
                Some(body),
                Some(("If-Match", format!("\"{rev}\""))),
            )?;
            let written = revision(&reply)?;
            if written <= rev {
                return Err(Error::Invalid);
            }
            rev = written;
        }
        Ok(State {
            version: 1,
            device: Zeroizing::new(desk.export_local()?),
            revision: rev,
            base: set.pages.into_iter().collect(),
            pending: Pages::new(),
            approval: None,
        })
    }

    fn apply(&self, set: &mut PageSet) -> Result<bool> {
        let mut book = Library::load_saved(&set.doc).map_err(|_| Error::Invalid)?;
        if self.0.base.keys().any(|id| book.snapshot(id).is_none()) {
            return Err(Error::NeedsReview);
        }
        check_new(
            set,
            self.0
                .pending
                .keys()
                .filter(|id| !self.0.base.contains_key(*id) && book.snapshot(id).is_none()),
        )?;
        let mut changed = false;
        for (id, text) in &self.0.pending {
            let remote = book.snapshot(id);
            if remote.as_ref() == Some(text) {
                continue;
            }
            if let Some(base) = self.0.base.get(id) {
                book.reconcile(id, base, None);
                if !book.reconcile(id, text, remote.as_deref()).is_empty() {
                    return Err(Error::Conflict);
                }
            } else {
                if remote.is_some() {
                    return Err(Error::NeedsReview);
                }
                book.reconcile(id, text, None);
                set.meta.membership.push(PageMember {
                    id: id.clone(),
                    rev: 1,
                    in_vault: true,
                });
            }
            let merged = book.snapshot(id).ok_or(Error::Invalid)?;
            book.note_written(id, &merged);
            if let Some((_, current)) = set.pages.iter_mut().find(|(existing, _)| existing == id) {
                *current = merged;
            } else {
                set.pages.push((id.clone(), merged));
            }
            changed = true;
        }
        if !book.conflicts().is_empty() {
            return Err(Error::Conflict);
        }
        set.doc = book.save();
        Ok(changed)
    }
}
