import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
import { authHeaders, makeDevice } from "../relay/worker/auth.js";

const [native, glue, oldGlue] = process.argv.slice(2);
async function load(path) {
  const url = pathToFileURL(path);
  const api = await import(url);
  await api.default({ module_or_path: await readFile(new URL("omacus_sync_web_bg.wasm", url)) });
  return api;
}

function mixedVersions(owner, other) {
  function parse(raw) {
    const result = JSON.parse(raw);
    assert(result.ok, result.message);
    return result;
  }
  const { id, words } = parse(owner.startNew("https://relay.example"));
  const picks = [3, 7, 11].map(i => [i, words[i - 1]]);
  const { account } = parse(owner.confirmSaved(id, JSON.stringify(picks)));
  const restored = parse(other.importLocal(parse(owner.exportLocal(id)).file));
  assert.equal(restored.account, account);
  const joiner = parse(other.startJoin());
  const { chain, wrap } = parse(owner.approveDevice(id, joiner.device));
  const pages = [["garden", "12 tulips"]];
  const { packed } = parse(owner.packPages("", JSON.stringify(pages), ""));
  const { record } = parse(owner.sealPages(id, packed));
  parse(other.confirmLink(joiner.id));
  const linked = parse(other.openApprovalPages(joiner.id, chain, wrap, record));
  assert.deepEqual(parse(other.unpackPages(linked.packed)).pages, pages);
  const recovery = parse(other.startRecovery(words.join(" ")));
  assert.equal(parse(other.acceptRecovery(recovery.id)).account, account);
  const recovered = parse(other.recoveryOpenPages(recovery.id, record));
  assert.deepEqual(parse(other.unpackPages(recovered.packed)).pages, pages);
}

const current = await load(glue);
const { PreviewPeer } = current;
if (oldGlue) {
  const old = await load(oldGlue);
  assert.equal(old.PreviewPeer, undefined);
  mixedVersions(old, current);
  mixedVersions(current, old);
  console.log("Mixed builds: checkpoint, device approval and recovery passed both ways");
}

const b64 = bytes => Buffer.from(bytes).toString("base64");
const decode = text => Buffer.from(text, "base64");
const web = PreviewPeer.generate();
const legacy = await makeDevice("00".repeat(32));
const child = spawn(native, [], { stdio: ["pipe", "pipe", "inherit"] });
const finished = once(child, "exit");
const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
const read = async () => JSON.parse((await lines.next()).value);

async function checkRelay(pinned, { body, signature }) {
  const key = await crypto.subtle.importKey("raw-public", pinned, "ML-DSA-65", false, ["verify"]);
  const headers = await authHeaders(legacy, "PUT", "/v1/preview", body, 42);
  const oldKey = await crypto.subtle.importKey("raw", legacy.pub, "Ed25519", false, ["verify"]);
  const nonce = Buffer.from(headers["x-omacus-nonce"], "hex");
  const oldSignature = Buffer.from(headers["x-omacus-signature"], "hex");
  assert(await crypto.subtle.verify("Ed25519", oldKey, oldSignature, PreviewPeer.request_bytes(body, nonce)));
  const message = PreviewPeer.request_bytes(body, new Uint8Array(16).fill(5));
  assert(await crypto.subtle.verify("ML-DSA-65", key, decode(signature), message));
  message[0] ^= 1;
  assert(!await crypto.subtle.verify("ML-DSA-65", key, decode(signature), message));
}

try {
  const peer = await read();
  const pinned = decode(peer.sign);
  const receive = decode(peer.receive);
  assert.equal(receive.length, 1184);
  child.stdin.write(JSON.stringify({ sign: b64(web.verify_key()), receive: b64(web.receive_key()) }) + "\n");
  const incoming = await read();
  const signature = decode(incoming.signature);
  await checkRelay(pinned, incoming);
  assert(web.accepts(pinned, incoming.body, signature));
  assert(!web.accepts(pinned, incoming.body + " ", signature));
  assert(!web.accepts(web.verify_key(), incoming.body, signature));
  const outgoing = web.sample(receive);
  await checkRelay(web.verify_key(), JSON.parse(outgoing));
  child.stdin.end(outgoing + "\n");
  assert.deepEqual(await finished, [0, null]);
  const start = performance.now();
  for (let i = 0; i < 20; i++) {
    assert(web.sample(receive));
    assert(web.accepts(pinned, incoming.body, signature));
  }
  console.log(`Native ↔ WASM passed; average WASM sample + accept: ${((performance.now() - start) / 20).toFixed(2)} ms`);
} finally {
  child.kill();
  web.free();
}
