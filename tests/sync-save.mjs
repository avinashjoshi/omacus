// An edit typed while a save is in flight must stay unsaved.
// Two phones that each edit offline both keep their lines: the one that was
// offline merges when its pages differ from the last synced copy.
import { readFileSync } from "node:fs";
import {
  approvalCard, beginSave, chipLabel, dedupeWelcome, declinedCovers, finishSave, followWaits,
  keepUnlessTombstone, leaveMessage, liveDeliveryMs, mergeTombstones, noteLocalEdit, NOTICE_PULL_MS,
  noticeWait, openedLabel, POLL_SOON_MS, noteTombstone, pagesDiffer, pagesLeftBehind, pagesOnlyHere,
  pollWait, publishedSlots, removalSentence, setMark, showTurnOnSync,
} from "../site/app/sync-save.mjs";

function assert(cond, message) {
  if (!cond) throw new Error(message);
}

// A joining device has the set's settings in the copy it is installing. A
// background pull beside that install wrote this device's own over them.
assert(followWaits("join-confirm") === true, "a pull ran beside the first copy of a join");
assert(followWaits("pages-here") === true, "a pull ran before the choice to bring local pages into sync");
assert(followWaits("join") === true, "a pull ran while a join was waiting");
assert(followWaits("recover") === true, "a pull ran beside recovery");
assert(followWaits("linked") === false, "a linked device stopped following");
assert(followWaits("approve") === false, "an approval stopped following");
assert(followWaits(undefined) === false, "a closed card stopped following");

// A notice from the socket is pulled sooner than an ordinary follow-up.
assert(NOTICE_PULL_MS <= 150, "a notice from the other device waited before the pull");
assert(NOTICE_PULL_MS < POLL_SOON_MS, "a notice waited as long as a follow-up");
assert(noticeWait(60000) === NOTICE_PULL_MS, "the first notice after a quiet spell waited");
assert(noticeWait(Infinity) === NOTICE_PULL_MS, "the first notice ever waited");
// The other device is typing: a notice every half second is not a pull every half second.
assert(noticeWait(400) === POLL_SOON_MS, "every notice in a burst pulled at once");

// The device list says when another device was last opened.
const day = 86400;
const noon = 1794873600;
assert(openedLabel(noon, noon - 60) === "Opened today", "a device opened a minute ago");
assert(openedLabel(noon, noon - day - 5) === "Opened yesterday", "a device opened yesterday");
assert(openedLabel(noon, noon - 12 * day) === "Opened 12 days ago", "a device opened twelve days ago");
assert(openedLabel(noon, noon - 90 * day) === "Opened over a month ago", "a device left in a drawer");
assert(openedLabel(noon, noon + 500) === "Opened today", "a clock that is ahead went negative");

const inflight = { dirty: true, editGen: 2 };
const started = beginSave(inflight);
noteLocalEdit(inflight);
finishSave(inflight, started);
assert(inflight.dirty === true, "an edit during a save was marked saved");
assert(inflight.editGen === 3, "the edit was not counted");

const quiet = { dirty: true, editGen: 4 };
const at = beginSave(quiet);
assert(finishSave(quiet, at) === false, "a quiet save stayed dirty");
assert(quiet.dirty === false, "a finished save stayed marked unsaved");

const earlier = { dirty: true, editGen: 1 };
noteLocalEdit(earlier);
const again = beginSave(earlier);
finishSave(earlier, again);
assert(earlier.dirty === false, "the edit that started the save was left unsaved");

const sealed = {
  objects: [{ id: "trip" }],
  slots: JSON.stringify([{ objectId: "trip", serverRev: 3 }, { objectId: "pantry", serverRev: 8 }]),
};
const slots = JSON.parse(publishedSlots(sealed, { objects: [{ id: "trip", revision: 4 }] }));
assert(slots[0].serverRev === 4 && slots[1].serverRev === 8, "the checkpoint dropped changed or unchanged slot revisions");
let refused = false;
try {
  publishedSlots(sealed, { objects: [] });
} catch {
  refused = true;
}
assert(refused, "a missing object acknowledgement was checkpointed");

const synced = [["trip", "ferry = 40\n"]];
const phoneA = [["trip", "ferry = 40\nbread $2\n"]];
const phoneB = [["trip", "ferry = 40\ncake $5\n"]];
const fresh = [["trip", "ferry = 40\n"], ["market", "milk $3\n"]];
assert(pagesDiffer(synced, phoneB) === true, "an offline edit was treated as already synced");
assert(pagesDiffer(synced, synced) === false, "an unchanged phone would merge a deleted line back");
assert(pagesDiffer(synced, fresh) === true, "a new page edited offline was treated as already synced");
assert(pagesDiffer(null, synced) === true, "a phone with no synced copy ignored its pages");
assert(pagesDiffer([], []) === false, "two empty copies differed");
assert(pagesDiffer(phoneA, phoneB) === true, "bread and cake were treated as the same page");

const desktop = [["pantry", "oats\n"], ["kept", "ferry = 40\n"]];
const phone = [["kept", "ferry = 40\n"]];
const fromDesktop = keepUnlessTombstone(phone, desktop, []);
assert(fromDesktop.pages.some((row) => row[0] === "pantry"), "a page only on the desktop was dropped by the phone");
assert(fromDesktop.removed.length === 0, "a missing page was deleted on the phone");
const fromPhone = keepUnlessTombstone(desktop, phone, []);
assert(fromPhone.pages.some((row) => row[0] === "pantry") && fromPhone.pages.some((row) => row[0] === "kept"), "a page only on the phone was dropped by the desktop");
const oneDelete = keepUnlessTombstone(desktop, phone, [{ id: "pantry", rev: 1 }]);
assert(oneDelete.removed.length === 1 && oneDelete.removed[0] === "pantry", "a tombstone left the page in place");
assert(!oneDelete.pages.some((row) => row[0] === "pantry"), "a tombstoned page stayed in the list");
assert(oneDelete.pages.some((row) => row[0] === "kept"), "a tombstone removed the page that stayed");
const two = keepUnlessTombstone(
  [["pantry", "oats\n"], ["kept", "ferry = 40\n"], ["harbor", "cake\n"]],
  [["harbor", "cake\n"]],
  [{ id: "pantry", rev: 1 }, { id: "kept", rev: 2 }],
);
assert(two.held === false, "two signed deletes waited");
assert(two.removed.length === 2 && two.removed.includes("pantry") && two.removed.includes("kept"), "two signed deletes left the pages");
assert(!two.pages.some((row) => row[0] === "pantry" || row[0] === "kept"), "two signed deletes stayed in the list");
assert(two.pages.some((row) => row[0] === "harbor"), "two signed deletes removed the page that stayed");
const mass = keepUnlessTombstone(
  [["pantry", "oats\n"], ["kept", "ferry = 40\n"], ["harbor", "cake\n"]],
  [],
  [{ id: "pantry", rev: 1 }, { id: "kept", rev: 2 }, { id: "harbor", rev: 3 }],
);
assert(mass.held === true, "more than two deletes were applied");
assert(mass.removed.length === 0, "more than two deletes removed a page");
assert(mass.asked.length === 3, "more than two deletes did not ask");
assert(mass.pages.some((row) => row[0] === "pantry") && mass.pages.some((row) => row[0] === "kept") && mass.pages.some((row) => row[0] === "harbor"), "more than two deletes dropped the pages");
const keptAfterNo = keepUnlessTombstone(
  [["pantry", "oats\n"], ["kept", "ferry = 40\n"], ["harbor", "cake\n"]],
  [],
  [{ id: "pantry", rev: 1 }, { id: "kept", rev: 2 }, { id: "harbor", rev: 3 }],
  [{ id: "pantry", rev: 1 }, { id: "kept", rev: 2 }, { id: "harbor", rev: 3 }],
);
assert(keptAfterNo.held === false && keptAfterNo.removed.length === 0, "a declined delete was applied again");
assert(keptAfterNo.pages.length === 3, "a declined delete dropped a page");
assert(declinedCovers([{ id: "pantry", rev: 2 }], { id: "pantry", rev: 2 }) === true, "a declined delete was asked again");
assert(declinedCovers([{ id: "pantry", rev: 1 }], { id: "pantry", rev: 2 }) === false, "a newer delete was treated as already declined");
const welcome = "# Welcome to Omacus\nA note.\n";
const folded = dedupeWelcome([
  ["welcome-b", welcome],
  ["welcome-a", welcome],
  ["welcome-c", "# Welcome to Omacus\nferry\n"],
  ["pantry", "Pantry\noats\n"],
  ["kept", "Pantry\noats\n"],
], []);
assert(folded.pages.some((row) => row[0] === "welcome-a") && !folded.pages.some((row) => row[0] === "welcome-b"), "two identical welcome pages both stayed");
assert(folded.pages.some((row) => row[0] === "welcome-c"), "a different welcome page was folded away");
assert(folded.pages.some((row) => row[0] === "pantry") && folded.pages.some((row) => row[0] === "kept"), "two pages that only share a title were folded");
assert(folded.removed.length === 1 && folded.removed[0] === "welcome-b", "the welcome duplicate was not the later id");
assert(folded.tombstones.some((row) => row.id === "welcome-b"), "the welcome duplicate was not a signed delete");
assert(removalSentence(3).includes("3 pages") && removalSentence(3).includes("keep them"), "the prompt did not name the count");
const tombs = noteTombstone([], "pantry");
assert(tombs.length === 1 && tombs[0].id === "pantry" && tombs[0].rev === 1, "a delete was not recorded");
assert(noteTombstone(tombs, "pantry")[0].rev === 2, "deleting again did not advance the record");
const pending = new Set(["pantry"]);
const activeDelete = mergeTombstones(tombs, [], desktop, pending, desktop);
assert(activeDelete.length === 1, "a pending delete was undone by the other device's old copy");
assert(keepUnlessTombstone(phone, desktop, activeDelete).pages.length === 1, "an offline delete was reimported from the other device");
assert(keepUnlessTombstone(phone, desktop, activeDelete).removed.includes("pantry"), "the deleted page was left in the incoming document");
assert(mergeTombstones(tombs, [], desktop, pending, [["pantry", "bread\n"]]).length === 0, "an offline delete discarded a newer edit to the same page");
assert(mergeTombstones(tombs, [], desktop, new Set()).length === 0, "a restore did not supersede an acknowledged delete");
assert(mergeTombstones([], tombs, phone, pending).length === 0, "a pending restore was undone by the other device's delete");
assert(mergeTombstones([], tombs, phone, new Set())[0].rev === 1, "a signed delete was lost when the page was already absent");
assert(mergeTombstones(tombs, [{ id: "pantry", rev: 4 }], phone, pending)[0].rev === 4, "concurrent deletes rewound the signed revision");
const remoteKept = [["kept", "ferry = 40\n"]];
const localBoth = [["kept", "ferry = 40\n"], ["pantry", "oats\n"]];
const onlyHere = pagesOnlyHere(localBoth, remoteKept);
assert(onlyHere.length === 1 && onlyHere[0][0] === "pantry" && onlyHere[0][1] === "oats\n", "a page only on this phone was dropped");
assert(pagesOnlyHere(localBoth, localBoth).length === 0, "a shared page was treated as only here");
assert(pagesOnlyHere([], remoteKept).length === 0, "an empty phone invented a page");
const left = pagesLeftBehind(
  [["pantry", "oats\n"], ["kept", "1\n"]],
  [["kept", "1\n"]],
);
assert(left.length === 1 && left[0][0] === "pantry" && left[0][1] === "oats\n", "a synced page missing remotely was not kept for Recently deleted");
assert(pagesLeftBehind([["scratch", "local\n"]], [["scratch", "local\n"]]).length === 0, "a page still in the list was parked");
assert(pagesLeftBehind(null, []).length === 0, "a phone with no synced copy parked a page");
assert(showTurnOnSync({}) === true, "a fresh phone hid Turn on sync");
assert(showTurnOnSync({ account: "", removed: false, paused: false }) === true, "an empty account hid Turn on sync");
assert(showTurnOnSync({ account: "harbor", paused: false, removed: false }) === false, "a linked phone still offered Turn on sync");
assert(showTurnOnSync({ paused: true }) === false, "a paused phone was treated as not set up");
assert(showTurnOnSync({ removed: true }) === false, "a removed phone was treated as not set up");
assert(pollWait({ soon: true, hidden: true, dirty: true }) === 400, "an edit in a hidden tab waited a minute");
assert(pollWait({ dirty: true }) === 400, "an unsaved edit waited longer than the debounce");
assert(pollWait({ saving: true }) === 400, "a save in flight waited longer than the debounce");
assert(pollWait({ soon: true }) === 800, "a focus pull waited for the idle delay");
assert(pollWait({}) === 2000, "a quiet tab with no socket waited half a minute");
assert(pollWait({ live: true }) === 30000, "a live socket still polled every couple of seconds");
assert(pollWait({ hidden: true }) === 60000, "a hidden tab polled as if it were visible");
assert(pollWait({ hidden: true, dirty: true }) === 400, "backgrounding postponed an edit");
assert(pollWait({ offline: true, dirty: true }) === 30000, "the offline client kept hammering the mailbox");
assert(pollWait({ failures: 1, dirty: true, live: true }) === 2000, "a failed save hid behind a live socket");
assert(pollWait({ failures: 2, dirty: true }) === 4000, "a repeated failure did not back off");
assert(pollWait({ failures: 9, dirty: true }) === 30000, "backoff grew without a bound");
assert(liveDeliveryMs() === 400, "a desktop edit was not scheduled inside half a second");
assert(approvalCard([{ id: "pantry", state: "pending", created: 1_000 }], "pantry", 2_000, 1_000, 5 * 60 * 1000) === "open", "a fresh approval closed");
assert(approvalCard([], "pantry", 2_000, 1_000, 5 * 60 * 1000) === "expired", "a missing approval stayed open");
assert(approvalCard([{ id: "pantry", state: "rejected", created: 1_000 }], "pantry", 2_000, 1_000, 5 * 60 * 1000) === "expired", "a refusal stayed on the card");
assert(approvalCard([{ id: "pantry", state: "pending", created: 1_000 }], "pantry", 1_000 + 5 * 60 * 1000 + 1, 1_000, 5 * 60 * 1000) === "expired", "an old code stayed open");
assert(setMark("harbor-set") === "71f1e7", "the set code changed");
assert(setMark("") === "", "an empty set invented a code");
assert(chipLabel({ live: true, member: true }) === "Live", "a connected device said Synced");
assert(chipLabel({ member: true }) === "Syncing", "a device with no socket said Offline");
assert(chipLabel({ member: true, offline: true }) === "Offline", "a failed request said Syncing");
assert(chipLabel({ error: true }) === "Not saved", "a request with no reply said the server answered");
assert(chipLabel({ error: true, reached: true, message: "That copy could not be read." }) === "Syncing", "a reply from the server said Not saved");
assert(chipLabel({ clock: true, error: true, reached: true }) === "Check the time", "a wrong clock said Not saved");
assert(chipLabel({ missed: true, error: true, reached: true }) === "Couldn't read", "a refused read said Not saved");
{
  const told = leaveMessage({ message: "The clock on this phone or computer is off. Set the time, then try again.", status: 400 }, true);
  assert(told.includes("clock on this phone or computer"), "turn off hid the server's sentence");
  assert(told.includes("still on the list"), "turn off dropped the list sentence");
  assert(!told.startsWith("Couldn't reach sync"), "a reply was called unreachable");
  const offline = leaveMessage({ message: "Offline. Your pages are still here.", offline: true }, true);
  assert(offline.startsWith("Sync is offline"), "no reply was given the server's sentence");
  assert(offline.includes("turn off only here"), "turn off here was dropped");
}
assert(pollWait({ member: true }) === 2000, "a dropped socket stopped the ordinary poll");
assert(chipLabel({ syncing: true, live: true, member: true }) === "Syncing", "a save hid behind Live");
assert(!chipLabel({}).includes("Synced"), "an empty status said Synced");

const appSource = readFileSync(new URL("../site/app/app.js", import.meta.url), "utf8");
const saveSettings = appSource.slice(appSource.indexOf("function saveSettings"), appSource.indexOf("function themeName"));
assert(saveSettings.includes("noteSyncEdit()"), "a settings change stayed on this device");

console.log("sync save ok");
