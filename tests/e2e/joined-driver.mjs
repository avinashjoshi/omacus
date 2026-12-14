import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { writeFileSync, chmodSync } from "node:fs";

export const LIVE = process.env.OMACUS_LIVE_SYNC || "";
export const BOX = LIVE || "http://127.0.0.1:8798";
const BIN = process.env.OMACUS_BIN || "target/debug/omacus";

export function startBox() {
  const child = spawn(process.execPath, ["--import", "./relay/worker/register-cf.mjs", "tests/e2e/relay-box.mjs"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("sync box did not start")), 8000);
    child.stdout.on("data", (buf) => {
      if (String(buf).includes("ready")) {
        clearTimeout(timer);
        resolve();
      }
    });
    child.once("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`sync box exited ${code}`));
    });
  });
  return { child, ready };
}

export function secretFile(path, text) {
  writeFileSync(path, text.endsWith("\n") ? text : `${text}\n`, { mode: 0o600 });
  chmodSync(path, 0o600);
}

export async function mint() {
  const minted = await fetch(BOX + "/v1/admin/codes", {
    method: "POST",
    headers: { authorization: "Bearer admin-test-key-value", "content-type": "application/json" },
    body: JSON.stringify({ uses: 8, label: "Harbor", expires: "2099-01-01" }),
  });
  if (!minted.ok) throw new Error(`access code ${minted.status}`);
  return (await minted.json()).code;
}

export function startDriver(dir, env) {
  const child = spawn(BIN, [], {
    env: {
      ...process.env,
      OMACUS_E2E_SYNC: "1",
      OMACUS_E2E_DIR: dir,
      OMACUS_DATA_DIR: dir,
      OMACUS_SYNC_URL: BOX,
      OMACUS_NO_UPDATE_CHECK: "1",
      RUST_LOG: "",
      ...env,
    },
    stdio: ["pipe", "pipe", "inherit"],
  });
  const pending = [];
  const waiters = [];
  const rl = createInterface({ input: child.stdout });
  rl.on("line", (line) => {
    if (!line.startsWith("{")) return;
    if (waiters.length) waiters.shift()(line);
    else pending.push(line);
  });
  return {
    child,
    send(cmd, ms = 60000) {
      child.stdin.write(`${cmd}\n`);
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`driver timed out on ${cmd.split(" ")[0]}`)), ms);
        const take = (line) => {
          clearTimeout(timer);
          const msg = JSON.parse(line);
          if (!msg.ok) reject(new Error(`${msg.cmd || cmd} ${msg.error || "sync failed"}`));
          else resolve(msg);
        };
        if (pending.length) take(pending.shift());
        else waiters.push(take);
      });
    },
  };
}

export async function joinWith(page, code, name) {
  await page.getByRole("button", { name: "Turn on sync" }).first().click();
  await page.getByRole("button", { name: "Set up sync" }).click();
  await page.getByRole("button", { name: "My pages already sync on another device" }).click();
  await page.getByRole("textbox", { name: "Name this phone or computer" }).fill(name);
  await page.locator("[data-join-code]").fill(code);
  await page.getByRole("button", { name: "Join", exact: true }).click();
}
