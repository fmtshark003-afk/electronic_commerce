import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { browser } from "@wdio/globals";

const instance = "B";
const barrierDir = process.env.ELECTRONIC_COMMERCE_WDIO_BARRIER_DIR;

describe("G7.2 native Tauri dual-instance IPC — instance B", () => {
  it("invokes registered backend commands and synchronizes with instance A", async () => {
    assert.ok(barrierDir, "barrier directory must be supplied by the parent runner");
    mkdirSync(barrierDir, { recursive: true });

    const status = await browser.tauri.execute(({ core }) =>
      core.invoke("get_local_data_status")
    );
    const runtime = await browser.tauri.execute(({ core }) =>
      core.invoke("wdio_test_runtime_info")
    );

    assert.equal(status.databaseReady, true);
    assert.ok(status.schemaVersion >= 7);
    assert.equal(status.appDataDir, runtime.appDataDir);
    assert.equal(runtime.webdriverPort, process.env.TAURI_WEBDRIVER_PORT);
    assert.ok(Number.isInteger(runtime.pid) && runtime.pid > 0);

    const result = {
      instance,
      pid: runtime.pid,
      appDataDir: runtime.appDataDir,
      schemaVersion: runtime.schemaVersion,
      webdriverPort: runtime.webdriverPort,
      databaseReady: status.databaseReady
    };
    const ownFile = join(barrierDir, "instance-B.json");
    const peerFile = join(barrierDir, "instance-A.json");
    writeFileSync(ownFile, JSON.stringify(result, null, 2), { flag: "wx" });

    const deadline = Date.now() + 90000;
    while (!existsSync(peerFile)) {
      if (Date.now() >= deadline) {
        throw new Error("Timed out waiting for instance A to complete real IPC");
      }
      await new Promise((resolve) => setTimeout(resolve, 200));
    }

    const peer = JSON.parse(readFileSync(peerFile, "utf8"));
    assert.notEqual(result.pid, peer.pid, "the two Tauri applications must be distinct OS processes");
    assert.notEqual(result.webdriverPort, peer.webdriverPort, "each embedded WebDriver server must use a distinct port");
    assert.equal(result.appDataDir, peer.appDataDir, "both processes must use the same isolated app-data directory");
    assert.equal(result.schemaVersion, peer.schemaVersion);
  });
});
