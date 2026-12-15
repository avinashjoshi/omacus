import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { LIVE, mint, secretFile, startBox, startDriver } from "./joined-driver.mjs";

if (LIVE) throw new Error("This test only uses the loopback relay.");

const root = mkdtempSync(join(tmpdir(), "omacus-native-"));
const relay = startBox();
const children = [relay.child];
const invite = join(root, "invite");

function open(name) {
  const driver = startDriver(join(root, name), {
    OMACUS_E2E_PASS_FILE: join(root, `${name}-pass`),
    OMACUS_E2E_ACCESS_FILE: join(root, "access"),
    OMACUS_E2E_INVITE_FILE: invite,
    OMACUS_E2E_JOIN_FILE: invite,
  });
  children.push(driver.child);
  return driver;
}

async function restart(driver, name, text) {
  const closed = once(driver.child, "exit");
  await driver.send("quit");
  assert.equal((await closed)[0], 0);
  const reopened = open(name);
  await reopened.send("unlock");
  assert.equal((await reopened.send("text oats")).detail.text, text);
  return reopened;
}

async function exchange(sender, receiver, text) {
  const path = join(root, "edit.txt");
  writeFileSync(path, text);
  await sender.send(`rename oats ${path}`);
  await receiver.send(`await oats ${path} 20000`);
  assert.equal((await receiver.send("text oats")).detail.text, text);
}

try {
  await relay.ready;
  secretFile(join(root, "access"), await mint());
  for (const name of ["first", "second"]) {
    secretFile(join(root, `${name}-pass`), randomBytes(24).toString("hex"));
  }
  const first = open("first");
  const second = open("second");
  assert.equal((await first.send("setup")).detail.live, true);
  await first.send("invite");
  await second.send("join");
  await first.send("approve");
  assert.equal((await second.send("accept")).detail.live, true);
  assert.equal((await second.send("text oats")).detail.text, "# Oats\nbowl 2\n");

  const sent = "# Oats\nbowl 2\nmilk 4";
  await exchange(first, second, sent);
  const reopened = await restart(second, "second", sent);
  const reply = `${sent}\nhoney 5`;
  await exchange(reopened, first, reply);
  await restart(first, "first", reply);
  console.log("Native loopback sync passed: paired, edited both ways, reopened both profiles.");
} finally {
  for (const child of children) {
    if (child.exitCode === null && child.signalCode === null) child.kill();
  }
  rmSync(root, { recursive: true, force: true });
}
